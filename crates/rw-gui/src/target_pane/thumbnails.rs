//! コスチュームのサムネイル。
//!
//! ランタイム（scratch-vm）に `Command::GetCostumeThumbnail` を送り、
//! `Event::CostumeThumbnail { target, index, asset_id, image }` で **RGBA ピクセル**を受け取る
//! （ホストは PNG にエンコードしない）。受け取ったピクセルは
//! `rw_core::AppState::costume_thumbnails` に入り、ここで egui のテクスチャにする。
//! `image: None` は失敗応答（壊れたアセットを再要求しない）。届くまでは呼び出し側が
//! プレビュー領域だけ確保して何も描かない。

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use egui::ImageSource;
use egui::load::Bytes;
use rw_bridge::Runtime;
use rw_core::{AppState, Command, Target};

/// 返信のないまま次の要求を出すまでの初回待ち（秒）。以降は試行回数に応じて倍々に伸びる。
const MISSING_RETRY_SECS: f64 = 0.25;

/// 返信のない要求を何回まで送るか。ホストは必ず応答するので、これは「要求が届かなかった」
/// 場合の上限で、これを超えたらそのアセットは諦める（壊れたコスチュームを永久に要求し続けない）。
const MAX_THUMBNAIL_ATTEMPTS: u32 = 6;

/// 再生中に既に画面にあるサムネイルを再要求するまでに空ける秒数（約 3 Hz）。
const THROTTLE_SECS: f64 = 0.33;

/// `containers/sprite-selector-item.jsx:194-200` paints `.sprite-image`
/// (`max-width: 32px; max-height: 32px`, `sprite-selector-item.css:57-62`) as an `<img>` whose
/// `src` is the costume's own data URL (`lib/get-costume-url.js:8-42`), so Chromium rasterizes a
/// vector costume analytically at the layout size × `devicePixelRatio` × browser zoom. Anything
/// below that is upscaled by the GPU and reads as blurry/jagged, which is what a fixed 96px PNG
/// does once the browser is zoomed in.
const SPRITE_TILE_MAX: f32 = 32.0;

/// Upper bound for a rasterized vector tile.
///
/// The tile is 32 CSS px, so 1024 device pixels covers a 32× pixel ratio (browser zoom up to
/// 800% on a 4× display) and keeps the decoded texture at 1024² × 4 B = 4 MiB — comfortably
/// below the deferred loader's whole-cache budget (`MAX_BYTES`, 112 tiles × 768 KiB). Without a
/// cap a runaway zoom could allocate a texture larger than the entire cache and be evicted the
/// frame after it loaded, which would re-enqueue the same decode forever.
const THUMBNAIL_MAX_PX: u32 = 1024;

/// The longest-side device-pixel size a vector costume thumbnail must be rendered at.
///
/// `96` is the historical size and stays the floor so the canonical (ppp 1) captures decode and
/// paint exactly as before. Above that the raster grows with the tile's device size
/// (`32 × devicePixelRatio × browser zoom`) so a zoomed-in 32px `.sprite-image` is never upscaled
/// by the GPU — the blur the reporter saw. It is clamped to [`THUMBNAIL_MAX_PX`] to keep one
/// texture inside the deferred loader's byte budget.
///
/// This mirrors upstream: an `<img>` of the costume's data URL has a natural size well above the
/// 32px CSS box, so Chromium *downscales* it normally and re-rasterizes the vector at the larger
/// device size when the browser zooms in.
const THUMBNAIL_DEFAULT_PX: u32 = 96;

fn thumbnail_raster_size(pixels_per_point: f32) -> u32 {
    let tile_device_px = (SPRITE_TILE_MAX * pixels_per_point).ceil().max(1.0) as u32;
    tile_device_px
        .max(THUMBNAIL_DEFAULT_PX)
        .min(THUMBNAIL_MAX_PX)
}

/// The device-pixel size a visible costume tile's vector thumbnail should be rasterized at.
fn thumbnail_bucket(ctx: &egui::Context) -> u32 {
    thumbnail_raster_size(ctx.pixels_per_point())
}

/// One costume asset's request bookkeeping.
///
/// `attempts` counts requests sent since the last reply for this asset; any reply (success *or*
/// failure) resets it. `last_at` is the time of the last attempt, and the next attempt waits
/// `MISSING_RETRY_SECS * 2^attempts` (capped), so a request that never lands backs off instead of
/// hammering the host at 3 Hz.
#[derive(Clone, Debug)]
struct RequestState {
    asset_id: String,
    last_at: f64,
    attempts: u32,
    /// The thumbnail generation whose reply this entry already accounted for.
    last_answered_gen: u64,
}

impl RequestState {
    /// Earliest time the next attempt is allowed.
    fn next_at(&self) -> f64 {
        // `last_at` starts at -inf, so the first attempt is always allowed.
        let shift = self.attempts.min(5);
        self.last_at + MISSING_RETRY_SECS * (1u32 << shift) as f64
    }

    /// A *new* reply for this asset resets the backoff; repeating it for the same generation is
    /// a no-op so a painted failure reply cannot keep clearing its own backoff.
    fn answered(&mut self, generation: u64) {
        self.attempts = 0;
        self.last_at = f64::NEG_INFINITY;
        self.last_answered_gen = generation;
    }
}

struct CachedSource {
    generation: u64,
    uri: String,
    source: ImageSource<'static>,
}

thread_local! {
    /// 最後に同期したプロジェクト世代。変化したら全キャッシュを破棄する。
    static PROJECT_GEN: Cell<u64> = const { Cell::new(0) };
    /// 再生中のサムネイル要求スロットリング用最終時刻（秒）。
    static LAST_RUNNING_REQUEST: Cell<f64> = const { Cell::new(-1.0) };
    /// 再生中スロットリングで許可したフレームの pass 番号（同一フレーム内の全可視タイルを通す）。
    static RUNNING_ALLOW_PASS: Cell<u64> = const { Cell::new(u64::MAX) };
    /// 送信済みのリクエスト `(target_id, costume_index) -> そのアセットの試行状態`。
    static REQUESTED: RefCell<HashMap<(String, usize), RequestState>> = RefCell::new(HashMap::new());
    /// テクスチャ URI のキャッシュ（単調増加世代 `gen` で ABA 回避 & 毎フレームハッシュ回避）。
    static SOURCES: RefCell<HashMap<(String, usize), CachedSource>> = RefCell::new(HashMap::new());
    /// The bucket a thumbnail currently on screen was rasterized at, keyed with the generation it
    /// arrived in. A generation change (new asset, edited costume) invalidates the entry.
    static SATISFIED: RefCell<HashMap<(String, usize), (u64, u32)>> = RefCell::new(HashMap::new());
    /// The vector size of the request in flight for a key, and the generation it was sent at.
    static INFLIGHT_SIZE: RefCell<HashMap<(String, usize), (u64, u32)>> = RefCell::new(HashMap::new());
    /// The (generation, bucket) a request last completed at without satisfying `SATISFIED`
    /// (an older runtime, or a bitmap the runtime never upscales). Stops a pointless re-request
    /// loop while the tile stays on its current raster.
    static REQUESTED_BUCKET: RefCell<HashMap<(String, usize), (u64, u32)>> =
        RefCell::new(HashMap::new());
    /// ターゲットごとの最後に有効だったカレントコスチュームサムネイル（再生中の灰色チラつき防止）。
    static LAST_TARGET_SOURCE: RefCell<HashMap<String, (String, ImageSource<'static>)>> =
        RefCell::new(HashMap::new());
    /// 置換・削除で不要になったテクスチャ URI。次回の `sync_cache` で `ctx.forget_image` する。
    static STALE_URIS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The part of a costume-thumbnail URI that identifies the *costume*, not one raster of it:
/// `bytes://costume-thumb/{asset}` (the generation and size are dropped).
///
/// Every reply gets a new generation in its URI, so the deferred loader's exact-URI alias can
/// never bridge a zoom upgrade or an edited costume — the tile would blank until the new raster
/// decoded. This stable identity lets it keep painting the previous raster of the same costume
/// while the next one is in flight. `None` for any other image.
fn costume_thumb_identity(uri: &str) -> Option<&str> {
    const PREFIX: &str = "bytes://costume-thumb/";
    let rest = uri.strip_prefix(PREFIX)?;
    let (asset, _) = rest.split_once('/')?;
    Some(&uri[..PREFIX.len() + asset.len()])
}

/// Split the `bytes://costume-thumb/{asset}/{generation}/{w}x{h}.rgba` URI `source` builds back
/// into the raster's pixel size. `None` for any other image.
fn costume_thumb_size(uri: &str) -> Option<(u32, u32)> {
    const PREFIX: &str = "bytes://costume-thumb/";
    let rest = uri.strip_prefix(PREFIX)?;
    let size = rest.rsplit('/').next()?.strip_suffix(".rgba")?;
    let (w, h) = size.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn uri_still_referenced(uri: &str) -> bool {
    let in_sources = SOURCES.with(|sources| sources.borrow().values().any(|c| c.uri == uri));
    if in_sources {
        return true;
    }
    LAST_TARGET_SOURCE.with(|last| last.borrow().values().any(|(u, _)| u == uri))
}

/// プロジェクト切替・コスチューム編集／削除で不要になったサムネイルの
/// リクエスト状態と GPU テクスチャを解放する。毎フレーム先頭で呼ぶ。
pub fn sync_cache(ctx: &egui::Context, state: &AppState) {
    let _perf = crate::scroll_span("thumbnail-sync");
    let project_changed = PROJECT_GEN.with(|generation| {
        if generation.get() != state.thumbnail_project_gen {
            generation.set(state.thumbnail_project_gen);
            true
        } else {
            false
        }
    });
    if project_changed {
        LAST_RUNNING_REQUEST.with(|t| t.set(-1.0));
        RUNNING_ALLOW_PASS.with(|p| p.set(u64::MAX));
        REQUESTED.with(|requests| requests.borrow_mut().clear());
        SATISFIED.with(|satisfied| satisfied.borrow_mut().clear());
        INFLIGHT_SIZE.with(|inflight| inflight.borrow_mut().clear());
        REQUESTED_BUCKET.with(|bucket| bucket.borrow_mut().clear());
        SOURCES.with(|sources| {
            for cached in sources.borrow_mut().drain().map(|(_, v)| v) {
                ctx.forget_image(&cached.uri);
            }
        });
        LAST_TARGET_SOURCE.with(|last| {
            for (uri, _) in last.borrow_mut().drain().map(|(_, v)| v) {
                ctx.forget_image(&uri);
            }
        });
        STALE_URIS.with(|stale| {
            for uri in stale.borrow_mut().drain(..) {
                ctx.forget_image(&uri);
            }
        });
        return;
    }

    let targets_by_id: std::collections::HashMap<&str, &rw_core::Target> =
        state.targets.iter().map(|t| (t.id.as_str(), t)).collect();

    REQUESTED.with(|requests| {
        let mut requests = requests.borrow_mut();
        if !requests.is_empty() {
            requests.retain(|(target_id, index), state| {
                targets_by_id
                    .get(target_id.as_str())
                    .and_then(|t| t.costumes.get(*index))
                    .is_some_and(|c| c.asset_id == state.asset_id)
            });
        }
    });
    let still_exists = |key: &(String, usize)| {
        targets_by_id
            .get(key.0.as_str())
            .is_some_and(|t| key.1 < t.costumes.len())
    };
    SATISFIED.with(|satisfied| satisfied.borrow_mut().retain(|key, _| still_exists(key)));
    INFLIGHT_SIZE.with(|inflight| inflight.borrow_mut().retain(|key, _| still_exists(key)));
    REQUESTED_BUCKET.with(|bucket| bucket.borrow_mut().retain(|key, _| still_exists(key)));

    let mut candidates = Vec::new();
    LAST_TARGET_SOURCE.with(|last| {
        let mut last = last.borrow_mut();
        if !last.is_empty() {
            last.retain(|target_id, (uri, _)| {
                if targets_by_id.contains_key(target_id.as_str()) {
                    true
                } else {
                    candidates.push(uri.clone());
                    false
                }
            });
        }
    });
    SOURCES.with(|sources| {
        let mut sources = sources.borrow_mut();
        if !sources.is_empty() {
            sources.retain(|key, cached| {
                if state.costume_thumbnails.contains_key(key) {
                    true
                } else {
                    candidates.push(cached.uri.clone());
                    false
                }
            });
        }
    });
    STALE_URIS.with(|stale| {
        candidates.extend(stale.borrow_mut().drain(..));
    });
    for uri in candidates {
        if !uri_still_referenced(&uri) {
            ctx.forget_image(&uri);
        }
    }
}

/// サムネイルのテクスチャ。まだ届いていなければ `None`
/// （カレントコスチュームの切替直後・再生中は最後に有効だったサムネイルを保持して灰色チラつきを防ぐ）。
pub fn source(state: &AppState, target: &str, index: usize) -> Option<ImageSource<'static>> {
    let key = (target.to_owned(), index);
    let owner = state.targets.iter().find(|t| t.id == target);
    let is_current_costume =
        owner.is_some_and(|t| t.current_costume == index && !t.costumes.is_empty());

    // `Some(None)` is a failure reply: nothing to paint, and (importantly) the tile must not
    // keep asking. `None` is "not arrived yet".
    let Some(thumbnail) = state.costume_thumbnails.get(&key) else {
        if is_current_costume {
            return LAST_TARGET_SOURCE
                .with(|last| last.borrow().get(target).map(|(_, src)| src.clone()));
        }
        return None;
    };
    let generation = state.costume_thumbnail_gen.get(&key).copied().unwrap_or(0);
    // A *new* reply for this asset ends the retry backoff. Doing it on every paint would reset the
    // backoff for a failure reply each frame, so a broken costume would be retried 4x/s forever.
    REQUESTED.with(|requests| {
        if let Some(state) = requests.borrow_mut().get_mut(&key)
            && state.asset_id == thumbnail.asset_id
            && state.last_answered_gen != generation
        {
            state.answered(generation);
        }
    });
    let Some(image) = thumbnail.image.as_deref() else {
        if is_current_costume {
            return LAST_TARGET_SOURCE
                .with(|last| last.borrow().get(target).map(|(_, src)| src.clone()));
        }
        return None;
    };
    // The runtime rendered a vector costume at the requested size; remember the size that is
    // actually on screen so `request_at` only asks again once the device pixel ratio outgrows it.
    let raster = image.longest_side().min(THUMBNAIL_MAX_PX);
    SATISFIED.with(|satisfied| {
        satisfied
            .borrow_mut()
            .insert(key.clone(), (generation, raster));
    });
    // Only clear the in-flight marker once a raster at least as large as the request arrives;
    // an older, smaller payload that is still on screen must not look like the reply.
    INFLIGHT_SIZE.with(|inflight| {
        let mut inflight = inflight.borrow_mut();
        if inflight
            .get(&key)
            .is_none_or(|(gen_at, wanted)| *gen_at != generation || raster >= *wanted)
        {
            inflight.remove(&key);
        }
    });
    let (uri, src) = SOURCES.with(|sources| {
        let mut sources = sources.borrow_mut();
        // Fast path: the generation is unchanged, so the pixels are identical — never hash or copy
        // the whole RGBA buffer on every frame (the comment on `SOURCES` promises exactly this).
        if let Some(cached) = sources.get(&key)
            && cached.generation == generation
            && generation != 0
        {
            return (cached.uri.clone(), cached.source.clone());
        }
        let asset_id = owner
            .and_then(|t| t.costumes.get(index))
            .map_or("", |costume| costume.asset_id.as_str());
        // `w`/`h` in the URI let the loader size the texture without a header inside the payload.
        // The generation is unique per arrived raster, so it doubles as the cache-busting hash and
        // saves hashing megabytes of RGBA every frame.
        let uri = format!(
            "bytes://costume-thumb/{asset_id}/{generation}/{w}x{h}.rgba",
            w = image.width,
            h = image.height
        );
        // Share the state's buffer instead of copying it: a 1024px raster is 4 MiB, and the
        // loader hands this same `Arc` to egui's byte cache.
        let source = ImageSource::Bytes {
            uri: Cow::Owned(uri.clone()),
            bytes: Bytes::Shared(image.rgba.clone()),
        };
        if let Some(old) = sources.insert(
            key,
            CachedSource {
                generation,
                uri: uri.clone(),
                source: source.clone(),
            },
        ) {
            STALE_URIS.with(|stale| stale.borrow_mut().push(old.uri));
        }
        (uri, source)
    });
    if is_current_costume {
        LAST_TARGET_SOURCE.with(|last| {
            let mut last = last.borrow_mut();
            let same = last.get(target).is_some_and(|(old_uri, _)| *old_uri == uri);
            if !same && let Some((old_uri, _)) = last.insert(target.to_owned(), (uri, src.clone()))
            {
                STALE_URIS.with(|stale| stale.borrow_mut().push(old_uri));
            }
        });
    }
    Some(src)
}

/// 再生中は 30fps アニメーションでのフラッドを防ぐため要求を最大 3 Hz にスロットリングする。
///
/// The clock only throttles a *repeat* request for a key that is already on screen. A tile that
/// has never been painted (a freshly loaded project, a sprite scrolled into view for the first
/// time) is always requested on its first visible frame — that first tile is what the reporter
/// saw missing while the label sat at the top of the tile.
fn running_allows_request(ctx: &egui::Context, state: &AppState) -> bool {
    if !state.running {
        LAST_RUNNING_REQUEST.with(|t| t.set(-1.0));
        RUNNING_ALLOW_PASS.with(|p| p.set(u64::MAX));
        return true;
    }
    let pass = ctx.cumulative_pass_nr();
    if RUNNING_ALLOW_PASS.with(|p| p.get() == pass) {
        return true;
    }
    let now = ctx.input(|i| i.time);
    LAST_RUNNING_REQUEST.with(|last| {
        let prev = last.get();
        if prev < 0.0 || now - prev >= THROTTLE_SECS {
            last.set(now);
            RUNNING_ALLOW_PASS.with(|p| p.set(pass));
            true
        } else {
            false
        }
    })
}

/// 1 枚分のサムネイルを（まだなら）要求する。
pub fn request(
    ctx: &egui::Context,
    state: &AppState,
    rt: &mut dyn Runtime,
    target: &Target,
    index: usize,
) {
    let now = ctx.input(|i| i.time);
    request_at(ctx, now, state, rt, target, index);
}

/// 時刻付きで 1 枚分のサムネイルを要求する（可視中に 4 秒以上未着なら再要求可能）。
///
/// A vector costume is requested at the device-pixel size of the tile it is painted into
/// (`thumbnail_bucket`), so the browser-zoom case stays sharp; the payload that is already on
/// screen keeps painting until a newer one arrives, so zooming never blinks a tile back to its
/// placeholder. Bitmap costumes ignore `size` in the runtime (upstream serves them as bitmaps
/// too, `lib/get-costume-url.js:35-40`).
pub fn request_at(
    ctx: &egui::Context,
    now: f64,
    state: &AppState,
    rt: &mut dyn Runtime,
    target: &Target,
    index: usize,
) {
    if index >= target.costumes.len() {
        return;
    }
    let key = (target.id.clone(), index);
    let asset_id = target.costumes[index].asset_id.as_str();
    let is_vector = target.costumes[index]
        .data_format
        .eq_ignore_ascii_case("svg");
    let generation = state.costume_thumbnail_gen.get(&key).copied().unwrap_or(0);
    let wanted = thumbnail_bucket(ctx);

    // Only a reply for the *current* asset counts; anything else is "not arrived yet".
    let current = state
        .costume_thumbnails
        .get(&key)
        .filter(|thumbnail| thumbnail.asset_id == asset_id);
    match current {
        // A failure reply is final for this asset: stop asking (the host would only fail again)
        // until the costume's asset changes.
        Some(thumbnail) if thumbnail.image.is_none() => {
            REQUESTED.with(|requests| {
                requests.borrow_mut().remove(&key);
            });
            INFLIGHT_SIZE.with(|inflight| {
                inflight.borrow_mut().remove(&key);
            });
            return;
        }
        Some(_) if !is_vector => {
            // A bitmap thumbnail is final at any zoom.
            REQUESTED.with(|requests| {
                requests.borrow_mut().remove(&key);
            });
            REQUESTED_BUCKET.with(|bucket| {
                bucket.borrow_mut().remove(&key);
            });
            INFLIGHT_SIZE.with(|inflight| {
                inflight.borrow_mut().remove(&key);
            });
            return;
        }
        Some(_) => {
            // Already have pixels at (or above) the bucket this frame needs: nothing to do.
            let satisfied = SATISFIED.with(|satisfied| {
                satisfied
                    .borrow()
                    .get(&key)
                    .is_some_and(|(gen_at, size)| *gen_at == generation && *size >= wanted)
            });
            if satisfied {
                REQUESTED.with(|requests| {
                    requests.borrow_mut().remove(&key);
                });
                REQUESTED_BUCKET.with(|bucket| {
                    bucket.borrow_mut().remove(&key);
                });
                return;
            }
            // A newer request at this bucket already came back with a payload that is still too
            // small (an older runtime that ignores `size`, or a bitmap it never upscales).
            // `gen_at != generation` means a reply arrived since; stop asking.
            let gave_up = REQUESTED_BUCKET.with(|last| {
                last.borrow()
                    .get(&key)
                    .is_some_and(|(gen_at, asked)| *asked == wanted && *gen_at != generation)
            });
            if gave_up {
                return;
            }
        }
        None => {}
    }

    // When to send the next attempt, keyed by `(target, index, asset)`. `attempts` counts the
    // requests sent since the last reply for this asset; a reply (success or failure) resets it.
    let (attempts, next_at) = REQUESTED.with(|requests| {
        let mut requests = requests.borrow_mut();
        let entry = requests.entry(key.clone()).or_insert_with(|| RequestState {
            asset_id: asset_id.to_owned(),
            last_at: f64::NEG_INFINITY,
            attempts: 0,
            last_answered_gen: 0,
        });
        if entry.asset_id != asset_id {
            *entry = RequestState {
                asset_id: asset_id.to_owned(),
                last_at: f64::NEG_INFINITY,
                attempts: 0,
                last_answered_gen: 0,
            };
        }
        (entry.attempts, entry.next_at())
    });
    if now > 0.0 && now < next_at {
        return;
    }
    // Give up after a few unanswered requests. The host always answers, so reaching this cap
    // means the request never made it (the VM was mid-load, the queue dropped it); retrying
    // forever at 3 Hz would keep burning canvas work for a tile nobody can fix.
    if attempts >= MAX_THUMBNAIL_ATTEMPTS {
        return;
    }

    REQUESTED.with(|requests| {
        let mut requests = requests.borrow_mut();
        if let Some(entry) = requests.get_mut(&key) {
            entry.last_at = now;
            entry.attempts += 1;
        }
    });
    INFLIGHT_SIZE.with(|inflight| {
        inflight
            .borrow_mut()
            .insert(key.clone(), (generation, wanted));
    });
    REQUESTED_BUCKET.with(|bucket| {
        bucket
            .borrow_mut()
            .insert(key.clone(), (generation, wanted));
    });
    rt.send(Command::GetCostumeThumbnail {
        target: target.id.clone(),
        index,
        size: Some(wanted),
    });
}

/// スプライト一覧の可視行（＋プリフェッチ行）から個別にカレントコスチュームを要求する。
///
/// The 3 Hz throttle only applies while the project is running: it exists to stop an animated
/// costume from flooding the queue, and making a freshly loaded project's first paint wait for the
/// next slot is what left its sprite tiles blank. Per-key duplicates are always collapsed by
/// `REQUESTED`, so a visible tile queues at most one command either way.
pub fn request_target_current(
    ctx: &egui::Context,
    target: &Target,
    state: &AppState,
    rt: &mut dyn Runtime,
) {
    if state.running && !running_allows_request(ctx, state) {
        return;
    }
    let now = ctx.input(|i| i.time);
    request_at(ctx, now, state, rt, target, target.current_costume);
}

/// ステージと編集中のターゲットの現在のコスチュームを要求する。
/// スプライト一覧の可視タイルは `sprite_list` 側から `request_target_current` で要求する。
/// プロジェクト実行中は 30fps アニメーションでのフラッドを防ぐため、再要求のみ最大 3 Hz に
/// スロットリングする（未描画のタイルはこのフレームで要求する）。
pub fn request_visible(ctx: &egui::Context, state: &AppState, rt: &mut dyn Runtime) {
    sync_cache(ctx, state);
    let now = ctx.input(|i| i.time);
    if let Some(stage) = state.targets.iter().find(|t| t.is_stage) {
        request_at(ctx, now, state, rt, stage, stage.current_costume);
    }
    if let Some(editing) = state.editing()
        && !editing.is_stage
    {
        request_at(ctx, now, state, rt, editing, editing.current_costume);
    }
}

/// Load at the same size and with the same filtering as the regular egui image.
///
/// `rect` is the CSS-pixel box the image is painted into. SVGs are rasterized once, at exactly
/// the device-pixel size and sub-pixel origin they are painted at, so that the GPU samples the
/// texture 1:1 (see `deferred::decode_svg`).
pub(crate) fn load(
    ctx: &egui::Context,
    source: ImageSource<'_>,
    rect: egui::Rect,
) -> egui::load::TextureLoadResult {
    #[cfg(target_arch = "wasm32")]
    {
        return deferred::load(ctx, source, rect, None);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Look the URI up before touching the payload: the cache hit must not pay for copying or
        // even validating a multi-megabyte raster every frame.
        if let Some(uri) = source.uri()
            && let Some(texture) = native::cached(uri)
        {
            return Ok(egui::load::TexturePoll::Ready { texture });
        }
        if let Some(image) = costume_thumb_image(&source) {
            let uri = source.uri().unwrap_or_default();
            return native::load(ctx, &image, uri);
        }
        egui::Image::new(source).load_for_size(ctx, rect.size())
    }
}

/// The decoded raster of a costume thumbnail source, if it is one.
///
/// Every costume thumbnail is `bytes://costume-thumb/{asset}/{generation}/{w}x{h}.rgba` (see
/// [`source`]) carrying straight-alpha RGBA. Tokio-free native builds cannot run the wasm
/// canvas path, so they paint the raster headlessly here instead of handing the payload to an
/// image decoder that does not know the `.rgba` container.
#[cfg(not(target_arch = "wasm32"))]
fn costume_thumb_image(source: &ImageSource<'_>) -> Option<rw_core::ThumbnailImage> {
    // The payload is shared, so this borrows the very buffer `source` already holds instead of
    // copying a multi-megabyte raster on every frame. The native texture cache is keyed by the
    // URI, so it is checked before this is ever uploaded.
    let ImageSource::Bytes { uri, bytes } = source else {
        return None;
    };
    let (width, height) = costume_thumb_size(uri)?;
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    let Bytes::Shared(rgba) = bytes else {
        return None;
    };
    if width == 0 || height == 0 || rgba.len() != expected {
        return None;
    }
    Some(rw_core::ThumbnailImage {
        width,
        height,
        rgba: rgba.clone(),
    })
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::cell::RefCell;

    use egui::TextureHandle;
    use egui::load::{SizedTexture, TextureLoadResult, TexturePoll};

    /// Uploaded costume textures, in most-recently-used order, with a byte budget.
    ///
    /// Every costume thumbnail in the project plus the browser-zoom variants is at most a few MiB
    /// each, so a plain `clear()` at a fixed count would either keep tens of MiB or drop
    /// everything at once. This is a real LRU bounded by bytes: an entry the UI is still painting
    /// stays warm, and the oldest is dropped first.
    struct Cache {
        entries: Vec<(String, TextureHandle, usize)>,
        bytes: usize,
    }

    impl Cache {
        fn touch(&mut self, uri: &str) -> Option<TextureHandle> {
            let index = self.entries.iter().position(|(key, _, _)| key == uri)?;
            let entry = self.entries.remove(index);
            let handle = entry.1.clone();
            self.entries.push(entry);
            Some(handle)
        }

        fn insert(&mut self, uri: String, handle: TextureHandle, size: usize) {
            /// One screenful of zoomed 32 px tiles is a couple of MiB; hold several screens so
            /// scrolling back never re-uploads.
            const MAX_BYTES: usize = 64 * 1024 * 1024;
            if let Some(index) = self.entries.iter().position(|(key, _, _)| *key == uri) {
                let (_, _, old) = self.entries.remove(index);
                self.bytes = self.bytes.saturating_sub(old);
            }
            self.bytes += size;
            self.entries.push((uri, handle, size));
            while self.bytes > MAX_BYTES && self.entries.len() > 1 {
                let (_, _, size) = self.entries.remove(0);
                self.bytes = self.bytes.saturating_sub(size);
            }
        }
    }

    thread_local! {
        static CACHE: RefCell<Cache> = RefCell::new(Cache { entries: Vec::new(), bytes: 0 });
    }

    /// A texture already uploaded for this URI.
    pub(super) fn cached(uri: &str) -> Option<SizedTexture> {
        CACHE.with(|cache| {
            cache
                .borrow_mut()
                .touch(uri)
                .map(|handle| SizedTexture::from_handle(&handle))
        })
    }

    /// Upload a costume thumbnail that the native runtime already rasterized.
    pub(super) fn load(
        ctx: &egui::Context,
        image: &rw_core::ThumbnailImage,
        uri: &str,
    ) -> TextureLoadResult {
        let handle = CACHE.with(|cache| {
            let cached = cache.borrow_mut().touch(uri);
            if let Some(handle) = cached {
                return handle;
            }
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [image.width as usize, image.height as usize],
                &image.rgba,
            );
            let bytes = color.pixels.len() * size_of::<egui::Color32>();
            let handle = ctx.load_texture(uri.to_owned(), color, Default::default());
            cache
                .borrow_mut()
                .insert(uri.to_owned(), handle.clone(), bytes);
            handle
        });
        Ok(TexturePoll::Ready {
            texture: SizedTexture::from_handle(&handle),
        })
    }
}

/// Fit the raw <img> viewport into the tile. The SVG viewBox only maps artwork into that
/// viewport, and scratch-gui never applies costume bitmapResolution or the rotation center
/// to the CDN URL (containers/library-item.jsx:127-143, components/library-item/library-item.jsx:224-235).
pub(crate) fn library_image_rect(
    box_rect: egui::Rect,
    intrinsic: egui::Vec2,
    baseline: f32,
) -> egui::Rect {
    let scale = (box_rect.width() / intrinsic.x)
        .min(box_rect.height() / intrinsic.y)
        .min(1.0);
    let size = (intrinsic * scale).min(box_rect.size());
    // library-item.css:22,48-58,82-85: centered inline image with max-width/max-height.
    // A short image sits on the text baseline. A taller image sets the baseline itself.
    egui::Rect::from_min_size(
        egui::pos2(
            box_rect.center().x - size.x / 2.0,
            box_rect.top() + (baseline - size.y).max(0.0),
        ),
        size,
    )
}

/// Rasterize a library tile in the same box it will occupy when painted.
pub(crate) fn load_boxed(
    ctx: &egui::Context,
    source: ImageSource<'_>,
    rect: egui::Rect,
    baseline: f32,
) -> egui::load::TextureLoadResult {
    #[cfg(target_arch = "wasm32")]
    {
        deferred::load(ctx, source, rect, Some(baseline))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = baseline;
        egui::Image::new(source).load_for_size(ctx, rect.size())
    }
}

/// `usvg` options that never read the local filesystem.
///
/// `usvg::Options::default()` installs `ImageHrefResolver::default_string_resolver()`, which treats
/// any `<image href="…">` that is not a `data:` URI as a file path and `std::fs::read`s it. A
/// project could therefore read `/etc/passwd` (or any absolute/relative path) on native builds
/// (bug #15). `resolve_string` returning `None` keeps only `data:` images, which `resolve_data`
/// still decodes, and `resources_dir: None` stops relative paths from resolving at all.
pub(crate) fn safe_svg_options() -> resvg::usvg::Options<'static> {
    resvg::usvg::Options {
        resources_dir: None,
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod library_fit_tests {
    use super::{library_image_rect, safe_svg_options};
    use egui::{Pos2, Rect, vec2};
    const BOX: Rect = Rect::from_min_max(Pos2::ZERO, egui::pos2(124.0, 100.0));
    const BASELINE: f32 = 14.0;

    #[test]
    fn svg_fits_its_viewport_even_with_a_tiny_viewbox() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="496" height="372" viewBox="8 12 4 3">
            <rect x="8" y="12" width="4" height="3"/>
        </svg>"#;
        let tree = resvg::usvg::Tree::from_data(svg, &safe_svg_options()).unwrap();
        let intrinsic = vec2(tree.size().width(), tree.size().height());
        let fitted = library_image_rect(BOX, intrinsic, BASELINE);
        assert_eq!(fitted.min, Pos2::ZERO);
        assert_eq!(fitted.size(), vec2(124.0, 93.0));
    }

    #[test]
    fn thin_line_sits_on_the_inline_baseline() {
        let fitted = library_image_rect(BOX, vec2(248.0, 8.0), BASELINE);
        assert_eq!(fitted.size(), vec2(124.0, 4.0));
        assert_eq!(fitted.bottom(), BASELINE);
    }

    #[test]
    fn resolution_two_bitmap_fits_using_raw_pixels() {
        // A 2x costume with logical size 60×80 is still a 120×160 PNG in the library.
        let fitted = library_image_rect(BOX, vec2(120.0, 160.0), BASELINE);
        assert_eq!(fitted.min, egui::pos2(24.5, 0.0));
        assert_eq!(fitted.size(), vec2(75.0, 100.0));
    }

    /// True when a group subtree contains an `Image` node (a resolved `href`).
    fn group_has_image(group: &resvg::usvg::Group) -> bool {
        group.children().iter().any(|node| match node {
            resvg::usvg::Node::Image(_) => true,
            resvg::usvg::Node::Group(child) => group_has_image(child),
            _ => false,
        })
    }

    #[test]
    fn svg_options_never_read_local_files() {
        // `<image href="/etc/passwd">` must not be opened from disk (bug #15): the string resolver
        // returns `None`, so `usvg` keeps no image node with a file payload.
        let temp = std::env::temp_dir().join("rustwarp-svg-guard-probe.png");
        let mut pixmap = resvg::tiny_skia::Pixmap::new(2, 2).expect("create probe pixmap");
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(1, 2, 3, 255));
        std::fs::write(&temp, pixmap.encode_png().expect("encode probe png")).unwrap();
        let href = temp.to_string_lossy().replace('\\', "/");
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image width="10" height="10" href="{href}"/></svg>"#
        );
        let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &safe_svg_options())
            .expect("an SVG with a file href still parses");
        assert!(
            !group_has_image(tree.root()),
            "a file href must not be resolved to an image"
        );
        // Sanity check: the default resolver *is* the one that reads files, so this fix matters.
        if let Ok(default_tree) =
            resvg::usvg::Tree::from_data(svg.as_bytes(), &resvg::usvg::Options::default())
        {
            assert!(
                group_has_image(default_tree.root()),
                "sanity check: the default resolver reads the file"
            );
        }
        let _ = std::fs::remove_file(&temp);
    }

    #[test]
    fn svg_data_uris_still_resolve() {
        // `data:` images must keep working (Paper Minecraft's armour and inventory buttons).
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><image width="10" height="10" xlink:href="data:image/png;base64,{png}"/></svg>"#
        );
        let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &safe_svg_options()).unwrap();
        assert!(
            group_has_image(tree.root()),
            "a data: URI must still resolve"
        );
    }
}

/// Eviction order for the library thumbnail texture cache.
///
/// `last_used[i]` is the `egui::Context::cumulative_pass_nr` of the last frame that handed tile
/// `i` to the grid, `bytes[i]` its decoded size. Returns the indices to drop, least recently used
/// first, so the caller can remove them in reverse index order.
///
/// A tile painted in `pass` or `pass - 1` is *hot*. The grid looks every visible tile up again on
/// the next frame, so evicting one blanks its card for a frame and re-enqueues the identical
/// decode, which is the "thumbnails blink forever" bug at a far zoom-out where the whole gallery
/// is on screen at once (the visible set is larger than any fixed count budget). Hot tiles are
/// therefore never victims: the cache grows to the visible set, and only cold scroll-back is
/// dropped to meet `max_tiles` / `max_bytes`.
///
/// Tiles never handed to the grid yet (a decode that finished between frames) carry `last_used`
/// equal to the pass that stored them, which is what keeps a freshly decoded tile from being
/// evicted in the same call that inserted it.
pub(crate) fn eviction_victims(
    last_used: &[u64],
    bytes: &[usize],
    pass: u64,
    max_tiles: usize,
    max_bytes: usize,
) -> Vec<usize> {
    debug_assert_eq!(last_used.len(), bytes.len());
    let hot_floor = pass.saturating_sub(1);
    let mut count = last_used.len();
    let mut total: usize = bytes.iter().copied().sum();
    if count <= max_tiles && total <= max_bytes {
        return Vec::new();
    }
    // Cold candidates in LRU order. Hot tiles are simply absent from this list.
    let mut cold: Vec<usize> = (0..last_used.len())
        .filter(|&i| last_used[i] < hot_floor)
        .collect();
    cold.sort_by_key(|&i| (last_used[i], i));
    let mut victims = Vec::new();
    for index in cold {
        if count <= max_tiles && total <= max_bytes {
            break;
        }
        count -= 1;
        total = total.saturating_sub(bytes[index]);
        victims.push(index);
    }
    victims
}

#[cfg(test)]
mod eviction_policy_tests {
    use super::eviction_victims;

    #[test]
    fn a_tile_used_this_frame_or_the_last_is_never_evicted() {
        // 120 tiles all on screen at once, far above a 112-tile budget: every frame must keep
        // every one of them, which is the fix for the "all cards visible" blink.
        let last_used: Vec<u64> = (0..120).map(|i| if i % 3 == 0 { 7 } else { 6 }).collect();
        let bytes = vec![1024; 120];
        let victims = eviction_victims(&last_used, &bytes, 7, 112, 84 * 1024 * 1024);
        assert!(
            victims.is_empty(),
            "visible tiles were evicted: {victims:?}"
        );
        // Even a budget of zero keeps the visible set: that is the hard floor.
        assert!(eviction_victims(&last_used, &bytes, 7, 0, 0).is_empty());
    }

    #[test]
    fn cold_tiles_are_dropped_least_recently_used_first() {
        // Passes 1..=5 used tiles 0..=4; pass 7 paints 5..=9. Tiles 0..=4 are cold.
        let last_used = [1, 2, 3, 4, 5, 7, 7, 7, 7, 7];
        let bytes = [10; 10];
        let victims = eviction_victims(&last_used, &bytes, 7, 7, 1000);
        assert_eq!(victims, vec![0, 1, 2]);
        // Same input, byte bound only: one victim is enough to get under 80 bytes.
        let victims = eviction_victims(&last_used, &bytes, 7, 1000, 80);
        assert_eq!(victims, vec![0, 1]);
    }

    #[test]
    fn a_freshly_stored_tile_counts_as_used_in_the_storing_pass() {
        // `store` records the current pass, so the tile it just inserted is hot for that pass and
        // the next one; it may only be evicted once it has been off screen for a full frame.
        let last_used = [9, 9, 8];
        let bytes = [1; 3];
        assert!(eviction_victims(&last_used, &bytes, 9, 1, 1).is_empty());
        // One pass later, tile 2 (stored at pass 8) is cold and can go.
        assert_eq!(eviction_victims(&last_used, &bytes, 10, 2, 100), vec![2]);
    }
}

/// Number of library/target thumbnails the deferred loader still has queued.
///
/// The wasm loader above renders a tile as [`egui::load::TexturePoll::Pending`] while its job is in
/// the frame-budgeted queue, and that queue is invisible to
/// [`egui::Context::has_pending_images`]. `rw-app`'s pixel-test driver has to poll this so it does not
/// screenshot a library grid full of empty cards (`tools/pixeldiff/common.mjs` `settle()` reads the
/// same number through `window.rustwarpTest.thumbnailsPending()`).
///
/// Native builds load through egui's own loader, so they always report `0`.
pub fn pending_count(ctx: &egui::Context) -> usize {
    #[cfg(target_arch = "wasm32")]
    {
        deferred::pending_count(ctx)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = ctx;
        0
    }
}

#[cfg(target_arch = "wasm32")]
mod deferred {
    use std::{
        collections::{HashMap, VecDeque},
        sync::{Arc, Mutex},
    };

    use super::safe_svg_options;
    use egui::{
        Context, Id, ImageSource, Rect, TextureHandle, TextureOptions, Vec2,
        emath::GuiRounding,
        load::{
            BytesPoll, ImagePoll, LoadError, SizeHint, SizedTexture, TextureLoadResult, TexturePoll,
        },
    };
    use wasm_bindgen::{JsCast as _, closure::Closure};
    use wasm_bindgen_futures::{JsFuture, spawn_local};

    /// Library grid tiles visible at once in the canonical 1280×720 viewport.
    ///
    /// scratch-gui `components/library/library.css:13` (`.library-scroll-grid` padding: `.5rem` = 8px)
    /// and `components/library-item/library-item.css:4-10` (160px item + `margin: $space` 8px each
    /// side = 176px column pitch): `floor((1280 - 2*8) / 176) = 7` columns, which is what the
    /// reference captures show. Rows: the grid viewport is
    /// `720 - header 50px (units.css:12 $library-header-height: 3.125rem) - filter bar 72px
    /// (library.css:27)` = 598px, i.e. `ceil(598 / 176) = 4` rows including the partly visible one.
    const VISIBLE_TILES: usize = 7 * 4;

    /// One screenful plus three screens of scroll-back, so a return scroll never re-decodes.
    /// The previous 512/32MiB pair was smaller than the *decoded* size of one screenful of
    /// full-resolution backdrops (a 960×720 costume is 2.64MiB of `Color32`, so 32MiB held only 12
    /// tiles against ~28 visible ones) and evicted tiles that were still on screen.
    ///
    /// This budget is a soft ceiling: [`evict`] never drops a tile the grid painted in the last two
    /// passes, so the extension gallery at a far zoom-out (all ~120 cards visible at once) keeps
    /// every one of them even though it exceeds `MAX_TILES`. Blinking every visible thumbnail to
    /// meet a count budget is far worse than holding one extra screenful of textures.
    const MAX_TILES: usize = VISIBLE_TILES * 4;

    /// Worst retained tile after `fitted_target`: the widest library image is a featured extension
    /// card (`library-item.css:107-108` 300px minus the 2px border = 296px, `aspect-ratio: 2` →
    /// 296×148 CSS px). At the highest capture profile (DPR 2) that is 592×296 = 175,232 texels,
    /// i.e. 700KiB of `Color32`; a regular 160px tile is 248×200 = 194KiB. Budget with headroom.
    const TILE_BUDGET_BYTES: usize = 768 * 1024;
    const MAX_BYTES: usize = MAX_TILES * TILE_BUDGET_BYTES;

    const LOAD_BUDGET_MS: f64 = 4.0;
    /// Budget for a drain pass with no pointer movement or wheel input.
    ///
    /// The 4 ms cap exists so a wheel event never waits behind a backlog of decodes while
    /// scrolling. With nobody touching the page there is no input to keep responsive, and the
    /// tiles the user is staring at are what matters, so the pass gets long enough to clear a
    /// screenful in one or two tasks instead of one tile per 4 ms task.
    const IDLE_BUDGET_MS: f64 = 14.0;
    /// How long a tile may count as in flight before [`pending_count`] stops reporting it.
    ///
    /// A healthy decode finishes in well under a second; this only exists so a stalled or
    /// never-resolving URI cannot keep the capture driver waiting forever. It is shorter than both
    /// the pixel-test driver's `goto` budget (9 s) and `settle()`'s own thumbnail deadline (15 s),
    /// so the driver always wins the race and takes the shot.
    const INFLIGHT_TIMEOUT_MS: f64 = 6_000.0;

    struct Job {
        key: Id,
        uri: String,
        hint: SizeHint,
        /// The CSS-pixel box the image is painted into, for `decode_svg`.
        box_rect: Rect,
        pixels_per_point: f32,
        /// Baseline of the inline image's line box, for regular library tiles.
        baseline: Option<f32>,
    }

    enum Tile {
        Queued,
        Failed(LoadError),
        Ready(TextureHandle, Vec2),
    }

    #[derive(Default)]
    struct Cache {
        entries: HashMap<Id, Tile>,
        jobs: VecDeque<Job>,
        /// Keys the loader has enqueued but not finished, with the `performance.now()` they were
        /// first enqueued at. `pending_count` ignores entries older than its own timeout so a tile
        /// egui's loader never resolves cannot stall a capture forever.
        inflight: HashMap<Id, f64>,
        loaded: VecDeque<(Id, usize)>,
        /// Pass number in which a tile was last handed to the UI, for second-chance eviction.
        used: HashMap<Id, u64>,
        /// The ready key currently standing in for a URI. A tile whose device-pixel key changed
        /// (scroll or zoom) keeps painting this texture until the new size decodes, so scrolling
        /// never flashes an empty card (see [`load`]).
        ready_by_uri: HashMap<String, Id>,
        /// The most recent ready key per costume identity (see [`costume_thumb_identity`]).
        ready_by_identity: HashMap<String, Id>,
        bytes: usize,
        scheduled: bool,
    }

    type SharedCache = Arc<Mutex<Cache>>;

    /// Every thumbnail key the loader has not finished yet.
    ///
    /// A job that is handed back to egui's own image loader leaves `entries` and is not re-enqueued
    /// (egui retries the URI itself), but it stays in `inflight` until
    /// [`INFLIGHT_TIMEOUT_MS`] expires, so the count is non-zero exactly while library tiles are
    /// still on their way. This is the queue [`egui::Context::has_pending_images`] cannot see, and
    /// what made the canonical `library-backdrop` capture screenshot a grid of empty cards.
    pub(crate) fn pending_count(ctx: &Context) -> usize {
        let cache = ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<SharedCache>(Id::new("rw-thumbnail-textures"))
                .clone()
        });
        // Same accessor shape as `drain` below, so both read one clock.
        let clock = web_sys::window().and_then(|window| window.performance());
        let now = clock.as_ref().map_or(0.0, web_sys::Performance::now);
        let mut cache = cache.lock().unwrap();
        cache
            .inflight
            .retain(|_, since| now - *since < INFLIGHT_TIMEOUT_MS);
        cache.inflight.len()
    }

    pub(super) fn load(
        ctx: &Context,
        source: ImageSource<'_>,
        box_rect: egui::Rect,
        baseline: Option<f32>,
    ) -> TextureLoadResult {
        let (uri, bytes) = match source {
            ImageSource::Texture(texture) => return Ok(TexturePoll::Ready { texture }),
            ImageSource::Uri(uri) => (uri, None),
            ImageSource::Bytes { uri, bytes } => (uri, Some(bytes)),
        };
        // Animated images keep egui's per-frame loader.
        if ["gif", "webp"]
            .iter()
            .any(|ext| egui::load::has_extension(&uri, ext))
        {
            if let Some(bytes) = bytes {
                ctx.include_bytes(uri.to_string(), bytes);
            }
            return egui::Image::new(ImageSource::Uri(uri)).load_for_size(ctx, box_rect.size());
        }
        let pixels_per_point = ctx.pixels_per_point();
        let hint = egui::widgets::ImageSize::default().hint(box_rect.size(), pixels_per_point);
        let svg = egui::load::has_extension(&uri, "svg");
        // Reuse a raster as the list scrolls by whole device pixels.
        let origin_px = box_rect.min.to_vec2() * pixels_per_point;
        let phase = origin_px - origin_px.round();
        let key = Id::new((
            &uri,
            (svg || baseline.is_some()).then_some((
                hint,
                pixels_per_point.to_bits(),
                phase.x.to_bits(),
                phase.y.to_bits(),
                box_rect.width().to_bits(),
                box_rect.height().to_bits(),
            )),
            baseline.map(f32::to_bits),
        ));
        let cache = ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<SharedCache>(Id::new("rw-thumbnail-textures"))
                .clone()
        });
        let mut stale: Option<SizedTexture> = None;
        {
            let mut cache = cache.lock().unwrap();
            let pass = ctx.cumulative_pass_nr();
            // The device-pixel key changed (scroll, zoom or a resize): keep painting the texture
            // the grid already had for this URI while the new size decodes, and count it as used
            // so eviction cannot drop the texture that is still on screen. A job for the new key is
            // enqueued below and `store` repoints `ready_by_uri` at it. Without this the card drops
            // to its dark placeholder for every device-pixel of scroll and every zoom step.
            // It also stands in while the new key is queued or after its decode failed.
            let previous = cache
                .ready_by_uri
                .get(uri.as_ref())
                .copied()
                .or_else(|| {
                    // A new generation for the same costume: fall back to the raster that tile
                    // was already painting so a zoom upgrade or costume edit never blanks it.
                    let identity = super::costume_thumb_identity(uri.as_ref())?;
                    cache.ready_by_identity.get(identity).copied()
                })
                .filter(|id| *id != key);
            let stale_texture = previous.and_then(|id| match cache.entries.get(&id) {
                Some(Tile::Ready(handle, size)) => {
                    Some((id, SizedTexture::new(handle.id(), *size)))
                }
                _ => None,
            });
            if let Some((previous, texture)) = stale_texture
                && !matches!(cache.entries.get(&key), Some(Tile::Ready(..)))
            {
                cache.used.insert(previous, pass);
                stale = Some(texture);
            }
            let keyed = match cache.entries.get(&key) {
                Some(Tile::Queued) => Some(Err(TexturePoll::Pending { size: None })),
                Some(Tile::Failed(error)) => Some(Ok(Err(error.clone()))),
                Some(Tile::Ready(handle, size)) => {
                    Some(Ok(Ok(SizedTexture::new(handle.id(), *size))))
                }
                None => None,
            };
            if let Some(keyed) = keyed {
                cache.used.insert(key, pass);
                match keyed {
                    Err(poll) => {
                        return Ok(stale.map_or(poll, |texture| TexturePoll::Ready { texture }));
                    }
                    Ok(Err(error)) => {
                        return stale
                            .map(|texture| TexturePoll::Ready { texture })
                            .ok_or(error);
                    }
                    Ok(Ok(texture)) => {
                        // Keep `loaded` as an MRU-ordered list; `evict` rebuilds it into the LRU
                        // policy view.
                        if let Some(index) = cache.loaded.iter().position(|(id, _)| *id == key) {
                            let entry = cache.loaded.remove(index).unwrap_or((key, 0));
                            cache.loaded.push_back(entry);
                        }
                        return Ok(TexturePoll::Ready { texture });
                    }
                }
            }
            // Remote loaders repaint when the fetch finishes. Check for bytes before enqueuing
            // so a stalled request never drives a retry/repaint loop.
            if let Some(bytes) = bytes {
                ctx.include_bytes(uri.to_string(), bytes);
            } else {
                match ctx.try_load_bytes(&uri)? {
                    egui::load::BytesPoll::Pending { size } => {
                        return Ok(stale.map_or(TexturePoll::Pending { size }, |texture| {
                            TexturePoll::Ready { texture }
                        }));
                    }
                    egui::load::BytesPoll::Ready { .. } => {}
                }
            }
            cache.entries.insert(key, Tile::Queued);
            let clock = web_sys::window().and_then(|window| window.performance());
            let now = clock.as_ref().map_or(0.0, web_sys::Performance::now);
            // Keep the first enqueue time: a tile handed back to egui's loader is re-enqueued on
            // every frame, and refreshing the stamp would make `INFLIGHT_TIMEOUT_MS` never expire.
            cache.inflight.entry(key).or_insert(now);
            cache.jobs.push_back(Job {
                key,
                uri: uri.into_owned(),
                hint,
                box_rect,
                pixels_per_point,
                baseline,
            });
            if cache.scheduled {
                return Ok(
                    stale.map_or(TexturePoll::Pending { size: None }, |texture| {
                        TexturePoll::Ready { texture }
                    }),
                );
            }
            cache.scheduled = true;
        }
        schedule(ctx.clone(), cache);
        Ok(
            stale.map_or(TexturePoll::Pending { size: None }, |texture| {
                TexturePoll::Ready { texture }
            }),
        )
    }

    fn schedule(ctx: Context, cache: SharedCache) {
        let Some(window) = web_sys::window() else {
            return;
        };
        // A browser task yields to input and presentation between batches.
        let callback = Closure::once_into_js(move || drain(ctx, cache));
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
    }

    fn drain(ctx: Context, cache: SharedCache) {
        let clock = web_sys::window().and_then(|window| window.performance());
        let start = clock.as_ref().map_or(0.0, web_sys::Performance::now);
        // A wheel/pointer gesture must stay smooth; an idle page can spend the whole task on its
        // thumbnails, which is the common case right after a project load.
        let budget =
            if ctx.input(|i| i.pointer.any_down() || i.smooth_scroll_delta != egui::Vec2::ZERO) {
                LOAD_BUDGET_MS
            } else {
                IDLE_BUDGET_MS
            };
        let mut repaint = false;
        loop {
            let job = cache.lock().unwrap().jobs.pop_front();
            let Some(Job {
                key,
                uri,
                hint,
                box_rect,
                pixels_per_point,
                baseline,
            }) = job
            else {
                cache.lock().unwrap().scheduled = false;
                if repaint {
                    ctx.request_repaint();
                }
                return;
            };
            let _perf = crate::scroll_span("thumbnail-decode-upload");
            // Raster thumbnails are decoded by us so the canvas can resize them to the tile in
            // one step; `ctx.try_load_image` decodes at the source resolution, which for a 2x
            // 960×720 backdrop is 2.64MiB of `Color32` for a 128×96 box.
            let raster = !["svg", "gif", "webp"]
                .iter()
                .any(|ext| egui::load::has_extension(&uri, ext));
            let svg = egui::load::has_extension(&uri, "svg");
            // `bytes://costume-thumb/…` carries straight-alpha RGBA with its size in the URI, so
            // there is no PNG to inflate: the same 2D canvas paint as before runs on the raw
            // pixels. That removes the host's `canvas.toBlob` PNG encode and the
            // `createImageBitmap(blob)` decode from every tile, while keeping the exact
            // area-average downscale the tiles have always used.
            if let Some((width, height)) = super::costume_thumb_size(&uri) {
                let Ok(BytesPoll::Ready { bytes: rgba, .. }) = ctx.try_load_bytes(&uri) else {
                    // The bytes are included by `load`; a miss means the entry was dropped, so let
                    // the next frame re-enqueue exactly like the generic path does.
                    cache.lock().unwrap().entries.remove(&key);
                    repaint = true;
                    continue;
                };
                let ctx = ctx.clone();
                let cache = cache.clone();
                spawn_local(async move {
                    let image = decode_rgba_thumbnail(
                        &rgba,
                        width,
                        height,
                        hint,
                        box_rect,
                        pixels_per_point,
                        baseline,
                    )
                    .await;
                    let _perf = crate::scroll_span("thumbnail-decode-upload");
                    let result =
                        image.ok_or_else(|| LoadError::Loading("thumbnail paint failed".into()));
                    store(&ctx, &cache, key, uri, result);
                    ctx.request_repaint();
                });
            } else if svg && let Ok(BytesPoll::Ready { bytes, .. }) = ctx.try_load_bytes(&uri) {
                let image =
                    decode_svg(&bytes, box_rect, pixels_per_point, baseline).or_else(|| match ctx
                        .try_load_image(&uri, hint)
                    {
                        Ok(ImagePoll::Ready { image }) => Some(image),
                        _ => None,
                    });
                let result =
                    image.ok_or_else(|| LoadError::Loading("thumbnail decode failed".into()));
                store(&ctx, &cache, key, uri, result);
                repaint = true;
            } else if raster && let Ok(BytesPoll::Ready { bytes, .. }) = ctx.try_load_bytes(&uri) {
                let ctx = ctx.clone();
                let cache = cache.clone();
                spawn_local(async move {
                    let image =
                        decode_raster(&bytes, hint, box_rect, pixels_per_point, baseline).await;
                    let _perf = crate::scroll_span("thumbnail-decode-upload");
                    let image = image.or_else(|| match ctx.try_load_image(&uri, hint) {
                        Ok(ImagePoll::Ready { image }) => Some(image),
                        _ => None,
                    });
                    let result =
                        image.ok_or_else(|| LoadError::Loading("thumbnail decode failed".into()));
                    store(&ctx, &cache, key, uri, result);
                    ctx.request_repaint();
                });
            } else {
                let image = match ctx.try_load_image(&uri, hint) {
                    Ok(ImagePoll::Ready { image }) => Ok(image),
                    Ok(ImagePoll::Pending { .. }) => {
                        // egui's own loader will request a repaint when this URI resolves. Drop the
                        // cache entry (so a later frame retries through the same code path as
                        // before) but leave the key in `inflight`, which is what keeps the capture
                        // driver waiting for this tile.
                        cache.lock().unwrap().entries.remove(&key);
                        repaint = true;
                        if clock
                            .as_ref()
                            .is_none_or(|clock| clock.now() - start >= budget)
                        {
                            break;
                        }
                        continue;
                    }
                    Err(error) => Err(error),
                };
                store(&ctx, &cache, key, uri, image);
                repaint = true;
            }
            if clock
                .as_ref()
                .is_none_or(|clock| clock.now() - start >= budget)
            {
                break;
            }
        }
        if repaint {
            ctx.request_repaint();
        }
        schedule(ctx, cache);
    }

    fn store(
        ctx: &Context,
        cache: &SharedCache,
        key: Id,
        uri: String,
        image: Result<Arc<egui::ColorImage>, LoadError>,
    ) {
        let (tile, bytes) = match image {
            Ok(image) => {
                let source_size = image.source_size;
                let bytes = image.pixels.len() * size_of::<egui::Color32>();
                let handle = ctx.load_texture(uri.clone(), image, TextureOptions::LINEAR);
                (Tile::Ready(handle, source_size), bytes)
            }
            Err(error) => (Tile::Failed(error), 0),
        };
        let mut cache = cache.lock().unwrap();
        // A retried decode replaces the same key; count its bytes once.
        if let Some(index) = cache.loaded.iter().position(|(id, _)| *id == key) {
            if let Some((_, old_bytes)) = cache.loaded.remove(index) {
                cache.bytes -= old_bytes;
            }
        }
        // Dropping the previous handle frees that texture after this pass.
        let ready = matches!(tile, Tile::Ready(..));
        cache.entries.insert(key, tile);
        cache.inflight.remove(&key);
        if ready {
            // The newest raster for this URI supersedes any older key standing in for it.
            if let Some(identity) = super::costume_thumb_identity(&uri) {
                cache.ready_by_identity.insert(identity.to_owned(), key);
            }
            cache.ready_by_uri.insert(uri, key);
        }
        cache.loaded.push_back((key, bytes));
        cache.bytes += bytes;
        // `load` marks a hit as used on the frame that hands it out; a tile that finishes between
        // frames is stamped with the pass that stored it so it cannot be evicted before the grid
        // ever sees it. The policy treats `pass` and `pass - 1` as hot, so this is enough.
        cache.used.insert(key, ctx.cumulative_pass_nr());
        evict(&mut cache, ctx.cumulative_pass_nr());
    }

    /// Drop least-recently-used tiles until the cache fits [`MAX_TILES`] / [`MAX_BYTES`], but never
    /// one the grid painted in this pass or the previous one.
    ///
    /// A visible tile is looked up again every frame, so evicting it paints the frame blank and
    /// re-enqueues an identical decode: the "thumbnails blink forever" bug when a far zoom-out puts
    /// the whole ~120-card gallery on screen, where every fixed count/byte budget is smaller than
    /// the visible set. The policy therefore treats the last two passes as a hard floor (the cache
    /// grows past the budget instead of blinking) and only reclaims cold scroll-back.
    fn evict(cache: &mut Cache, pass: u64) {
        // Rebuild the flat view the policy expects. `loaded` is the authoritative set of resident
        // tiles; `used`/bytes are keyed by the same ids.
        let mut ids = Vec::with_capacity(cache.loaded.len());
        let mut last_used = Vec::with_capacity(cache.loaded.len());
        let mut sizes = Vec::with_capacity(cache.loaded.len());
        for (id, bytes) in &cache.loaded {
            ids.push(*id);
            last_used.push(cache.used.get(id).copied().unwrap_or(0));
            sizes.push(*bytes);
        }
        let victims = super::eviction_victims(&last_used, &sizes, pass, MAX_TILES, MAX_BYTES);
        if !victims.is_empty() {
            let mut drop: Vec<bool> = vec![false; ids.len()];
            for &index in &victims {
                drop[index] = true;
            }
            let mut keep = Vec::with_capacity(ids.len() - victims.len());
            for (i, (id, bytes)) in cache.loaded.drain(..).enumerate() {
                if drop[i] {
                    cache.bytes = cache.bytes.saturating_sub(bytes);
                    cache.entries.remove(&id);
                } else {
                    keep.push((id, bytes));
                }
            }
            cache.loaded = keep.into();
        }
        // Both maps are memo tables over `entries`/`loaded`; prune anything no longer resident so
        // they cannot grow with every device-pixel phase a scrolled tile passed through.
        let resident: std::collections::HashSet<Id> =
            cache.loaded.iter().map(|(id, _)| *id).collect();
        let ready_ids: std::collections::HashSet<Id> = cache
            .entries
            .iter()
            .filter(|(_, tile)| matches!(tile, Tile::Ready(..)))
            .map(|(id, _)| *id)
            .collect();
        cache.used.retain(|id, _| resident.contains(id));
        cache
            .ready_by_uri
            .retain(|_, key| resident.contains(key) && ready_ids.contains(key));
        cache
            .ready_by_identity
            .retain(|_, key| resident.contains(key) && ready_ids.contains(key));
    }

    /// Paint an already-decoded RGBA costume thumbnail into the tile.
    ///
    /// The host sends raw `ImageData` instead of a PNG, so the only remaining work is the same
    /// 2D-canvas placement and area-average downscale the tile has always used. Keeping it on a
    /// canvas preserves the exact pixels: `decode_raster`'s `paint_bitmap` already did this for a
    /// bitmap decoded from that PNG.
    async fn decode_rgba_thumbnail(
        bytes: &[u8],
        width: u32,
        height: u32,
        hint: SizeHint,
        box_rect: Rect,
        ppp: f32,
        baseline: Option<f32>,
    ) -> Option<Arc<egui::ColorImage>> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if width == 0 || height == 0 || bytes.len() < expected {
            return None;
        }
        // The tile is the same 2D-canvas paint the PNG path used (`imageSmoothingQuality: "high"`
        // area average into the box), so its pixels are unchanged while the PNG encode/inflate
        // pair is gone.
        let window = web_sys::window()?;
        let data = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
            wasm_bindgen::Clamped(&bytes[..expected]),
            width,
            height,
        )
        .ok()?;
        // `ImageData` -> `ImageBitmap` is a copy-free hand-off in Chromium. If the browser cannot
        // do it, put the raster on a canvas and draw from that instead; both are the same
        // `drawImage` filter.
        let bitmap = match window.create_image_bitmap_with_image_data(&data) {
            Ok(promise) => JsFuture::from(promise)
                .await
                .ok()
                .and_then(|value| value.dyn_into::<web_sys::ImageBitmap>().ok()),
            Err(_) => None,
        };
        if let Some(bitmap) = &bitmap {
            let image = paint_bitmap(&window, bitmap, hint, box_rect, ppp, baseline);
            bitmap.close();
            return image;
        }
        let canvas: web_sys::HtmlCanvasElement = window
            .document()?
            .create_element("canvas")
            .ok()?
            .dyn_into()
            .ok()?;
        canvas.set_width(width);
        canvas.set_height(height);
        let options = web_sys::ContextAttributes2d::new();
        options.set_will_read_frequently(true);
        let context: web_sys::CanvasRenderingContext2d = canvas
            .get_context_with_context_options("2d", &options)
            .ok()??
            .dyn_into()
            .ok()?;
        context.put_image_data(&data, 0.0, 0.0).ok()?;
        paint_drawable(
            &window,
            Drawable::Canvas(&canvas),
            hint,
            box_rect,
            ppp,
            baseline,
        )
    }

    /// Decode an already-fetched raster at the tile's size instead of its source resolution.
    async fn decode_raster(
        bytes: &[u8],
        hint: SizeHint,
        box_rect: Rect,
        ppp: f32,
        baseline: Option<f32>,
    ) -> Option<Arc<egui::ColorImage>> {
        let window = web_sys::window()?;
        let parts = js_sys::Array::of1(js_sys::Uint8Array::from(bytes).as_ref());
        let blob = web_sys::Blob::new_with_u8_array_sequence(&parts).ok()?;
        let bitmap: web_sys::ImageBitmap =
            JsFuture::from(window.create_image_bitmap_with_blob(&blob).ok()?)
                .await
                .ok()?
                .dyn_into()
                .ok()?;
        let image = paint_bitmap(&window, &bitmap, hint, box_rect, ppp, baseline);
        bitmap.close();
        image
    }

    /// The exact (fractional) size the CSS layout gives the image, never larger than the source.
    ///
    /// scratch-gui `components/library-item/library-item.css:80-83` `.library-item-image
    /// max-width/max-height` only shrinks, so the fitted box keeps the source aspect ratio and is
    /// clipped to the source size.
    ///
    /// Costume thumbnails take the [`paint_bitmap`] target branch instead, so this is only used
    /// for library tiles and the standalone costume-thumbnail fallback paths.
    fn fitted_target(natural: Vec2, hint: SizeHint) -> Vec2 {
        let target = match hint {
            SizeHint::Scale(scale) => natural * scale.into_inner(),
            SizeHint::Width(width) => natural * (width as f32 / natural.x),
            SizeHint::Height(height) => natural * (height as f32 / natural.y),
            SizeHint::Size {
                width,
                height,
                maintain_aspect_ratio: true,
            } => natural * (width as f32 / natural.x).min(height as f32 / natural.y),
            SizeHint::Size {
                width,
                height,
                maintain_aspect_ratio: false,
            } => Vec2::new(width as f32, height as f32),
        };
        // `paint_sized_texture` and `paint_thumbnail` clamp the paint scale to 1, so decoding
        // above the intrinsic size would only waste memory.
        target.min(natural).max(Vec2::splat(1.0))
    }

    /// Rasterize an SVG tile at the device-pixel rect it is actually painted into.
    ///
    /// The reference paints every library tile as an `<img>`
    /// (scratch-gui `components/library-item/library-item.jsx:224-232`) whose
    /// `.library-item-image { max-width: 100%; max-height: 100% }`
    /// (`library-item.css:80-83`) lays it out at `min(natural, box)` and lets Chromium rasterize
    /// the vector *once*, at that layout size, on the device pixel grid — with the layout box's
    /// sub-pixel origin baked into the rasterization.
    ///
    /// egui's `SvgLoader` instead fills the hint box (upscaling a 46px sprite to 100×100) and the
    /// GPU then minifies it onto the card, and painting at a fractional origin resamples it a
    /// second time; both blur the vector's edges. Rasterizing into the exact device-pixel span
    /// (`svg_target`) leaves a 1:1 texture, so the tile is a single analytic rasterization like
    /// the reference's `<img>`.
    fn decode_svg(
        bytes: &[u8],
        box_rect: Rect,
        ppp: f32,
        baseline: Option<f32>,
    ) -> Option<Arc<egui::ColorImage>> {
        // Never let a library thumbnail read the local filesystem (bug #15).
        let options = safe_svg_options();
        let tree = resvg::usvg::Tree::from_data(bytes, &options).ok()?;
        let natural = Vec2::new(tree.size().width(), tree.size().height());
        if natural.x <= 0.0 || natural.y <= 0.0 {
            return None;
        }
        let library_geometry =
            baseline.map(|baseline| library_raster_geometry(box_rect, natural, ppp, baseline));
        let target = if let Some((canvas, offset, size)) = library_geometry {
            SvgTarget {
                width: canvas.x.round() as u32,
                height: canvas.y.round() as u32,
                scale: Vec2::new(size.x / natural.x, size.y / natural.y),
                offset,
            }
        } else {
            svg_target(box_rect, natural, ppp)
        };
        let mut pixmap = resvg::tiny_skia::Pixmap::new(target.width, target.height)?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_row(
                target.scale.x,
                0.0,
                0.0,
                target.scale.y,
                target.offset.x,
                target.offset.y,
            ),
            &mut pixmap.as_mut(),
        );
        if let Some((_, offset, size)) = library_geometry {
            use resvg::tiny_skia::{FillRule, Mask, PathBuilder, Transform};

            // library-item.jsx:224-235 renders an <img> whose SVG viewport clips the artwork.
            // The full tile texture leaves room for SVG paths to spill outside that viewport.
            let viewport = resvg::tiny_skia::Rect::from_xywh(offset.x, offset.y, size.x, size.y)?;
            let mut mask = Mask::new(target.width, target.height)?;
            mask.fill_path(
                &PathBuilder::from_rect(viewport),
                FillRule::Winding,
                true,
                Transform::identity(),
            );
            pixmap.apply_mask(&mask);
        }
        // `source_size` is the texture's size in points: the caller paints it into exactly this
        // rect (`paint_sized_texture` fits it into the same box), so texels land on device pixels.
        let size = baseline.map_or_else(
            || Vec2::new(target.width as f32, target.height as f32) / ppp,
            |_| box_rect.size(),
        );
        Some(Arc::new(
            egui::ColorImage::from_rgba_premultiplied(
                [target.width as usize, target.height as usize],
                pixmap.data(),
            )
            .with_source_size(size),
        ))
    }

    /// Tolerance for the whole-device-pixel span of an SVG tile (see [`svg_target`]).
    ///
    /// The fitted size is `natural * (box / natural)`, which in `f32` is not always exactly `box`:
    /// an asset whose intrinsic width is 482 gives `124.00002` for a 124px box, and the `ceil`
    /// below then rounds a phantom device *pair* into the texture (126px with a 1px offset),
    /// which painted the whole tile 1px in and 2px short on the right and bottom. The excess is
    /// float noise, never a real fraction of a pixel, so it must not count.
    const SPAN_EPSILON: f32 = 1e-3;

    /// The device-pixel span a library `<img>` occupies inside `box_rect`, and the transform that
    /// maps the SVG's user coordinates into it.
    ///
    /// CSS `max-width`/`max-height` never upscale, so a 84.94×75.56 Beetle stays that size inside
    /// the 124×100 box (`library-item.css:80-83`). Horizontally the box centres the image
    /// (`text-align: center` inherited from `.library-item`, `library-item.css:17`), vertically
    /// the inline `<img>` sits on the first line box's top (`library-item.jsx:224-232` inside
    /// `.library-item-image-container`, `library-item.css:35-39`).
    ///
    /// The span is grown symmetrically around the box's centre to whole device pixels, so the
    /// caller's centred paint rect lands exactly on the texture's pixel grid; the fractional part
    /// moves into `offset` and is applied during rasterization.
    fn svg_target(box_rect: egui::Rect, natural: Vec2, ppp: f32) -> SvgTarget {
        let scale = (box_rect.width() / natural.x)
            .min(box_rect.height() / natural.y)
            .min(1.0);
        let size = natural * scale * ppp;
        // The layout position snapped to the device grid, exactly like `paint_sized_texture`'s
        // `round_to_pixels`, so the caller's rect and this texture describe the same pixels.
        let left_px = (box_rect.center().x * ppp).round();
        let top_px = (box_rect.top() * ppp).round();
        let half = (size.x / 2.0 - SPAN_EPSILON).ceil();
        SvgTarget {
            width: (2.0 * half).max(1.0) as u32,
            height: (box_rect.top() * ppp - top_px + size.y - SPAN_EPSILON)
                .ceil()
                .max(1.0) as u32,
            scale: Vec2::new(size.x / natural.x, size.y / natural.y),
            offset: Vec2::new(
                half - size.x / 2.0 + (box_rect.center().x * ppp - left_px),
                box_rect.top() * ppp - top_px,
            ),
        }
    }

    /// One SVG rasterization target: texture size in device pixels, user-space scale and the
    /// fractional origin inside the first texel.
    struct SvgTarget {
        width: u32,
        height: u32,
        scale: Vec2,
        offset: Vec2,
    }

    fn library_raster_geometry(
        box_rect: Rect,
        natural: Vec2,
        ppp: f32,
        baseline: f32,
    ) -> (Vec2, Vec2, Vec2) {
        let canvas = box_rect.round_to_pixels(ppp);
        let image = super::library_image_rect(box_rect, natural, baseline);
        (
            canvas.size() * ppp,
            (image.min - canvas.min) * ppp,
            image.size() * ppp,
        )
    }

    /// Anything the 2D context can draw: a decoded bitmap, a canvas holding `ImageData`, or an
    /// `HTMLImageElement`.
    pub(super) enum Drawable<'a> {
        Bitmap(&'a web_sys::ImageBitmap),
        Canvas(&'a web_sys::HtmlCanvasElement),
    }

    impl Drawable<'_> {
        fn natural(&self) -> Vec2 {
            match self {
                Self::Bitmap(bitmap) => Vec2::new(bitmap.width() as f32, bitmap.height() as f32),
                Self::Canvas(canvas) => Vec2::new(canvas.width() as f32, canvas.height() as f32),
            }
        }
    }

    fn paint_bitmap(
        window: &web_sys::Window,
        bitmap: &web_sys::ImageBitmap,
        hint: SizeHint,
        box_rect: Rect,
        ppp: f32,
        baseline: Option<f32>,
    ) -> Option<Arc<egui::ColorImage>> {
        paint_drawable(
            window,
            Drawable::Bitmap(bitmap),
            hint,
            box_rect,
            ppp,
            baseline,
        )
    }

    fn paint_drawable(
        window: &web_sys::Window,
        source: Drawable<'_>,
        hint: SizeHint,
        box_rect: Rect,
        ppp: f32,
        baseline: Option<f32>,
    ) -> Option<Arc<egui::ColorImage>> {
        let natural = source.natural();
        let (canvas_size, offset, draw_size, source_size) = if let Some(baseline) = baseline {
            let (canvas, offset, size) = library_raster_geometry(box_rect, natural, ppp, baseline);
            (canvas, offset, size, box_rect.size())
        } else {
            let size = fitted_target(natural, hint).round().max(Vec2::splat(1.0));
            (size, Vec2::ZERO, size, natural)
        };
        let width = canvas_size.x.round() as u32;
        let height = canvas_size.y.round() as u32;
        let canvas: web_sys::HtmlCanvasElement = window
            .document()?
            .create_element("canvas")
            .ok()?
            .dyn_into()
            .ok()?;
        canvas.set_width(width);
        canvas.set_height(height);
        let options = web_sys::ContextAttributes2d::new();
        options.set_will_read_frequently(true);
        let context: web_sys::CanvasRenderingContext2d = canvas
            .get_context_with_context_options("2d", &options)
            .ok()??
            .dyn_into()
            .ok()?;
        // `imageSmoothingEnabled`/`Quality` default to `true`/`"low"`; "high" is the
        // area-average filter the browser uses for a `<img>` scaled by CSS, which is what these
        // tiles replace (`library-item.css:80-83` `.library-item-image max-width/max-height`).
        context.set_image_smoothing_enabled(true);
        let _ = js_sys::Reflect::set(
            &context,
            &wasm_bindgen::JsValue::from_str("imageSmoothingQuality"),
            &wasm_bindgen::JsValue::from_str("high"),
        );
        match source {
            Drawable::Bitmap(bitmap) => {
                let _ = context.draw_image_with_image_bitmap_and_dw_and_dh(
                    bitmap,
                    f64::from(offset.x),
                    f64::from(offset.y),
                    f64::from(draw_size.x),
                    f64::from(draw_size.y),
                );
            }
            Drawable::Canvas(source) => {
                let _ = context.draw_image_with_html_canvas_element_and_dw_and_dh(
                    source,
                    f64::from(offset.x),
                    f64::from(offset.y),
                    f64::from(draw_size.x),
                    f64::from(draw_size.y),
                );
            }
        }
        let data = context
            .get_image_data(0.0, 0.0, f64::from(width), f64::from(height))
            .ok()?
            .data();
        // Keep `source_size` at the layout size so layout (CSS `max-width`/`max-height` gives a
        // fractional box, e.g. 126×94.5 for a 960×720 backdrop) is unchanged; only the texel count
        // shrinks.
        Some(Arc::new(
            egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &data.0)
                .with_source_size(source_size),
        ))
    }
}

#[cfg(test)]
mod request_backoff_tests {
    use super::{MISSING_RETRY_SECS, RequestState};

    fn state(attempts: u32) -> RequestState {
        RequestState {
            asset_id: "a".into(),
            last_at: 10.0,
            attempts,
            last_answered_gen: 0,
        }
    }

    #[test]
    fn unanswered_requests_back_off_exponentially() {
        // 0.25, 0.5, 1, 2, 4, 8 (capped shift), never a fixed 3 Hz hammer.
        assert_eq!(state(0).next_at(), 10.0 + MISSING_RETRY_SECS);
        assert_eq!(state(1).next_at(), 10.0 + MISSING_RETRY_SECS * 2.0);
        assert_eq!(state(2).next_at(), 10.0 + MISSING_RETRY_SECS * 4.0);
        assert_eq!(state(5).next_at(), 10.0 + MISSING_RETRY_SECS * 32.0);
        // The shift is capped, so a runaway attempt count cannot overflow the wait.
        assert_eq!(state(u32::MAX).next_at(), state(5).next_at());
    }

    #[test]
    fn a_reply_resets_the_backoff() {
        let mut s = state(4);
        s.answered(7);
        assert_eq!(s.attempts, 0);
        assert_eq!(s.last_at, f64::NEG_INFINITY);
        // A fresh first attempt is allowed immediately.
        assert!(s.next_at() < 0.0);
    }

    #[test]
    fn the_first_attempt_is_allowed_immediately() {
        let first = RequestState {
            asset_id: "a".into(),
            last_at: f64::NEG_INFINITY,
            attempts: 0,
            last_answered_gen: 0,
        };
        assert!(first.next_at() < 0.0);
    }
}

#[cfg(test)]
mod raster_size_tests {
    use super::{
        THUMBNAIL_MAX_PX, costume_thumb_identity, costume_thumb_size, thumbnail_raster_size,
    };

    /// `source` encodes the raster size in the URI and the loader reads it back; if these two
    /// disagree every costume tile silently drops to "decode failed".
    #[test]
    fn costume_thumb_size_round_trips_the_uri() {
        assert_eq!(
            costume_thumb_size("bytes://costume-thumb/abc123/7/96x72.rgba"),
            Some((96, 72))
        );
        assert_eq!(
            costume_thumb_size("bytes://costume-thumb/abc.def/12/1024x1024.rgba"),
            Some((1024, 1024))
        );
        // Any other URI (library tiles, backpack PNGs, sprites) is not a costume thumbnail.
        assert_eq!(
            costume_thumb_size("https://cdn.assets.scratch.mit.edu/internalapi/asset/x.svg/get/"),
            None
        );
        assert_eq!(costume_thumb_size("bytes://backpack/1.png"), None);
        assert_eq!(
            costume_thumb_size("bytes://costume-thumb/a/1/96x.rgba"),
            None
        );
    }

    /// Two rasters of the same costume share an identity even though their URIs (which carry the
    /// generation and the size) differ; different costumes never do.
    #[test]
    fn costume_thumb_identity_is_stable_across_generations() {
        let a = costume_thumb_identity("bytes://costume-thumb/abc123/7/96x72.rgba");
        let b = costume_thumb_identity("bytes://costume-thumb/abc123/8/128x96.rgba");
        assert_eq!(a, Some("bytes://costume-thumb/abc123"));
        assert_eq!(a, b);
        assert_ne!(
            a,
            costume_thumb_identity("bytes://costume-thumb/def456/1/96x96.rgba")
        );
        assert_eq!(costume_thumb_identity("https://cdn.example/x.svg"), None);
        assert_eq!(costume_thumb_identity("bytes://backpack/1.png"), None);
        assert_eq!(
            costume_thumb_identity("bytes://costume-thumb/noasset"),
            None
        );
    }

    /// The 32px tile (`sprite-selector-item.css:57-62`) needs `max(96, 32 × ppp)` device pixels:
    /// 96 is the historical floor that keeps the canonical ppp-1 captures identical, and above
    /// that it tracks the tile so a zoomed-in sprite is never upscaled by the GPU.
    #[test]
    fn raster_size_tracks_the_tile_and_ppp() {
        // ppp 1..3 (32/64/96 device px) all stay at the 96px floor.
        assert_eq!(thumbnail_raster_size(1.0), 96);
        assert_eq!(thumbnail_raster_size(2.0), 96);
        assert_eq!(thumbnail_raster_size(3.0), 96);
        // A 4× device pixel ratio (browser zoom or DPR) needs 128 device px.
        assert_eq!(thumbnail_raster_size(4.0), 128);
        assert_eq!(thumbnail_raster_size(8.0), 256);
        // Fractional zoom rounds up so the tile is never upscaled by the GPU.
        assert_eq!(thumbnail_raster_size(3.5), 112);
        assert_eq!(thumbnail_raster_size(0.0), 96, "never below the floor");
    }

    /// The tile asks for `max(96, 32 × ppp)`, clamped to the texture-budget cap by
    /// `thumbnail_raster_size`. `THUMBNAIL_MAX_PX` must stay large enough for a heavily zoomed
    /// 32px tile while keeping one texture well inside the deferred loader's byte budget.
    #[test]
    fn requested_size_is_capped() {
        assert!(
            THUMBNAIL_MAX_PX >= 1024,
            "cap must still cover a zoomed-in 32px tile"
        );
        // A pathological ppp is clamped.
        assert_eq!(thumbnail_raster_size(10_000.0), THUMBNAIL_MAX_PX);
    }
}
