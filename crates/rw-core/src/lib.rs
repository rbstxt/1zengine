//! エディタ全体で共有する状態と、ランタイム（scratch-vm）とのやり取りに使う型。
//! UI フレームワークに依存しない。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

pub mod modals;

pub use modals::*;

pub type TargetId = String;

thread_local! {
    /// The first uncaught error, if the app has crashed (`containers/error-boundary.jsx:24-31`).
    ///
    /// A thread-local, not an `AppState` field, because the two writers cannot reach the app
    /// instance: `rw-app`'s wasm panic hook runs with no `&mut App`, and `web/main.js` calls in from
    /// JS. `rw-app` reads it every frame and renders `CrashMessage` instead of the editor while it
    /// is `Some`, exactly like `containers/gui.jsx`/`containers/error-boundary.jsx`.
    static CRASH: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Record `message` as the first crash and return `true`.
///
/// Returns `false` without changing anything when a crash is already stored: the boundary keeps only
/// the first error (`containers/error-boundary.jsx:24-31`), and a later one must not swap out the
/// screen the user is reading.
pub fn capture_crash(message: impl Into<String>) -> bool {
    let message = message.into();
    CRASH.with_borrow_mut(|slot| {
        if slot.is_some() {
            return false;
        }
        *slot = Some(message);
        true
    })
}

/// The stored crash message, if any.
pub fn crash_message() -> Option<String> {
    CRASH.with_borrow(Clone::clone)
}

/// Drop the stored crash (tests, and a page reload starts from a fresh module anyway).
pub fn clear_crash() {
    CRASH.with_borrow_mut(|slot| *slot = None);
}

/// The `Component stack:` continuation `containers/error-boundary.jsx:60-69` appends.
///
/// The boundary wraps the whole editor at `containers/gui.jsx:216`
/// (`ErrorBoundaryHOC('Top Level App')`), so every error it catches reports the same top-level React
/// tree: the first two trimmed lines of `errorInfo.componentStack`, joined with a space and followed
/// by ` ...` (`containers/error-boundary.jsx:60-69`). RustWarp has no React tree, but its crash
/// screen is the same top-level boundary, so it renders the same continuation instead of a shorter
/// `.error-message` paragraph that would shift every centred box.
const TOP_LEVEL_COMPONENT_STACK: &str =
    "in GUI (created by Connect(GUI)) in Connect(GUI) (created by InjectIntl(Connect(GUI)))";

/// `containers/error-boundary.jsx:51-69` `formatErrorMessage`: the error string followed by
/// `\nComponent stack: <first two trimmed lines> ...`.
///
/// Callers pass the *rendered* error to [`capture_crash`], exactly like the reference renders
/// `formatErrorMessage()` before handing it to `CrashMessage`. Panics and host errors have no React
/// component stack, so they keep passing their message through unchanged.
pub fn format_crash_message(error: &str) -> String {
    format!("{error}\nComponent stack: {TOP_LEVEL_COMPONENT_STACK} ...")
}

/// エディタ中央のタブ。TurboWarp の「コード / コスチューム / 音」。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EditorTab {
    #[default]
    Code,
    Costumes,
    Sounds,
    Variables,
}

/// ステージの表示サイズ。TurboWarp の stage size toggle と同じ。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StageSizeMode {
    Small,
    Large,
    /// ステージを原寸で表示する（`STAGE_SIZE_MODES.full`）
    #[default]
    Full,
    /// 幅が足りないときに `Full` が解決される表示サイズ。トグルからは選ばない
    Constrained,
}

/// プロジェクトのステージ解像度（`state.scratchGui.customStageSize`）。既定は 480x360。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct StageSize {
    pub width: f32,
    pub height: f32,
}

impl Default for StageSize {
    fn default() -> Self {
        Self {
            width: 480.0,
            height: 360.0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Costume {
    pub name: String,
    pub asset_id: String,
    pub data_format: String,
    pub bitmap_resolution: f64,
    pub rotation_center_x: f64,
    pub rotation_center_y: f64,
    /// scratch-vm の `costume.size`（ピクセル単位の [幅, 高さ]）。
    /// アセット一覧の「W x H」表示に使う。古いランタイムは送らないので Option。
    #[serde(default)]
    pub size: Option<[f64; 2]>,
}

/// One costume thumbnail, already rasterized at the size the editor paints it.
///
/// The host hands over raw RGBA instead of a PNG: the only consumer is the texture upload, so a
/// PNG encode (JS `canvas.toBlob`) followed by a PNG decode (`createImageBitmap`) was pure
/// overhead on the frame path — and it happened for every tile of the sprite pane, the costume
/// list and the stage selector. `width`/`height` are the raster's pixel size; `rgba` is
/// `width * height * 4` bytes of straight (un-premultiplied) alpha, shared so the UI can hand the
/// same allocation to the texture loader without copying a multi-megabyte buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThumbnailImage {
    pub width: u32,
    pub height: u32,
    /// Straight-alpha RGBA, `width * height * 4` bytes. Shared, so the UI can hand the very same
    /// allocation to the texture loader without copying a multi-megabyte buffer.
    #[serde(default)]
    pub rgba: std::sync::Arc<[u8]>,
}

impl ThumbnailImage {
    /// Byte length of the RGBA payload; `0` if `width × height × 4` does not match `rgba.len()`.
    pub fn valid_len(&self) -> Option<usize> {
        let expected = (self.width as usize)
            .checked_mul(self.height as usize)?
            .checked_mul(4)?;
        (self.width > 0 && self.height > 0 && expected == self.rgba.len()).then_some(expected)
    }

    /// Longest side in pixels. A thumbnail is always rasterized from a costume's own aspect, so
    /// this is the number the request is compared by.
    pub fn longest_side(&self) -> u32 {
        self.width.max(self.height)
    }
}

/// A costume thumbnail as the editor caches it.
///
/// `image` is empty for a *failure* reply (the host always answers a request, even when the
/// costume cannot be rasterized), which lets the UI stop asking for a broken asset instead of
/// re-requesting it forever.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CostumeThumbnail {
    /// The asset the raster was rendered from; a reply for an older asset at the same index is
    /// dropped instead of painting the wrong costume.
    pub asset_id: String,
    pub image: Option<std::sync::Arc<ThumbnailImage>>,
}

/// A font listed by the TurboWarp project's font manager.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CostumeFont {
    pub name: String,
    pub family: String,
    pub data: Option<String>,
    #[serde(default)]
    pub system: bool,
    #[serde(default)]
    pub fallback: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Sound {
    pub name: String,
    pub asset_id: String,
    #[serde(default)]
    pub sound_id: String,
    pub data_format: String,
    pub rate: u32,
    pub sample_count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetVariable {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub is_cloud: bool,
}

/// scratch-vm の RenderedTarget を UI 向けに写したもの。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Target {
    pub id: TargetId,
    pub name: String,
    pub is_stage: bool,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub direction: f64,
    pub visible: bool,
    pub draggable: bool,
    pub rotation_style: String,
    pub current_costume: usize,
    pub costumes: Vec<Costume>,
    pub sounds: Vec<Sound>,
    #[serde(default)]
    pub variables: Vec<TargetVariable>,
}

/// UI 側からランタイムへ送る操作。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Command {
    GreenFlag,
    StopAll,
    SetEditingTarget {
        id: TargetId,
    },
    LoadProject {
        bytes: Vec<u8>,
    },
    LoadProjectUrl {
        url: String,
    },
    LoadProjectId {
        id: String,
    },
    SaveProject,
    SetTurboMode {
        enabled: bool,
    },
    SetFramerate {
        fps: u32,
    },
    SetInterpolation {
        enabled: bool,
    },
    SetHighQualityPen {
        enabled: bool,
    },
    SetStageSize {
        width: u32,
        height: u32,
    },
    GetToolbox {
        target: Option<TargetId>,
    },
    GetCostumeAsset {
        target: TargetId,
        index: usize,
    },
    GetCostumeThumbnail {
        target: TargetId,
        index: usize,
        /// Longest-side raster size in device pixels for a *vector* costume, so the source stays
        /// sharp at any browser zoom.
        ///
        /// Upstream paints the sprite selector with an `<img src="{costume data URL}">`
        /// (`containers/sprite-selector-item.jsx:50`, `lib/get-costume-url.js`), so a vector
        /// costume stays sharp at any browser zoom; a fixed 96px PNG turns into a blurry,
        /// jagged 32px tile once `devicePixelRatio × zoom` grows. The runtime renders the SVG
        /// at this size and leaves it alone for bitmaps (which upstream also serves as a
        /// bitmap). Older runtimes ignore the field (`#[serde(default)]`).
        #[serde(default)]
        size: Option<u32>,
    },
    GetSoundSamples {
        target: TargetId,
        index: usize,
    },
    /// scratch-blocks が VM に送るワークスペースイベントと同じ JSON を渡す
    BlockEvent {
        json: String,
    },
    OpenLibrary {
        kind: LibraryKind,
    },
    /// 上に当てはまらない操作。JS 側でメソッド名と引数を解釈する
    Raw {
        method: String,
        args_json: String,
    },
}

/// Compiler error reported by scratch-vm's `COMPILE_ERROR` event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompileError {
    pub sprite: String,
    pub error: String,
}

/// Featured project entry returned by Studio `27205657` (`tw-featured-projects`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeaturedProject {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub thumbnail: String,
}

/// ランタイムから UI に届く通知。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    ProjectLoaded,
    ProjectChanged,
    DismissPopups,
    CostumeFontsChanged {
        fonts: Vec<CostumeFont>,
    },
    ProjectMetadata {
        title: String,
        project_id: Option<String>,
        #[serde(default)]
        is_default: Option<bool>,
        #[serde(default)]
        author_username: Option<String>,
        #[serde(default)]
        author_id: Option<String>,
        #[serde(default)]
        author_thumbnail: Option<String>,
        #[serde(default)]
        instructions: String,
        #[serde(default)]
        credits: String,
    },
    HasCloudVariablesChanged {
        has_cloud_variables: bool,
    },
    FeaturedProjectsLoaded {
        #[serde(default)]
        projects: Vec<FeaturedProject>,
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        done: bool,
    },
    RouteChanged {
        player_only: bool,
        fullscreen: bool,
        #[serde(default)]
        project_id: Option<String>,
    },
    UsernameChanged {
        username: String,
    },
    OpenUsernameModal {
        #[serde(default)]
        must_change: bool,
    },
    CloudVariablesChanged {
        enabled: bool,
        #[serde(default)]
        available: Option<bool>,
        #[serde(default)]
        cloud_host: Option<String>,
    },
    /// The embedded VM's cloud provider wants to send one protocol message. The native shell
    /// owns the WebSocket connection and fills in the username/project id.
    CloudSend {
        method: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        value: Option<serde_json::Value>,
        #[serde(default)]
        new_name: Option<String>,
    },
    DeletionChanged {
        kind: Option<String>,
    },
    SecurityManagerPrompt {
        id: u64,
        kind: SecurityPromptKind,
        #[serde(default)]
        url: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        unsandboxed: bool,
        #[serde(default)]
        can_change_unsandboxed: bool,
    },
    SecurityManagerClose {
        id: u64,
    },
    UnknownPlatformPrompt {
        id: u64,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        url: Option<String>,
    },
    UnknownPlatformClose {
        id: u64,
    },
    ProjectLoadStart {
        #[serde(default)]
        creating: bool,
        #[serde(default)]
        remote: bool,
    },
    ProjectLoadEnd,
    ExtensionLoadError {
        message: String,
    },
    AssetProgress {
        loaded: usize,
        total: usize,
    },
    CompileError {
        sprite: String,
        error: String,
    },
    ClearCompileErrors,
    FileSystemAccessChanged {
        available: bool,
        #[serde(default)]
        handle_name: Option<String>,
    },
    WindowFullscreenChanged {
        fullscreen: bool,
    },
    RestorePointsUpdated {
        points: Vec<RestorePoint>,
        interval_minutes: u32,
        total_size: usize,
    },
    RestorePointThumbnail {
        id: u64,
        png: Option<Vec<u8>>,
    },
    RestorePointsError {
        message: String,
    },
    RestorePointExported {
        id: u64,
    },
    RestorePointStatus {
        status: String,
    },
    PeripheralConnectionLost {
        extension_id: String,
    },
    PeripheralListUpdate {
        #[serde(default)]
        peripherals: Vec<PeripheralInfo>,
    },
    PeripheralConnected {
        #[serde(default)]
        connected_extensions: Vec<String>,
    },
    PeripheralDisconnected {
        #[serde(default)]
        connected_extensions: Vec<String>,
    },
    PeripheralScanTimeout,
    PeripheralRequestError {
        #[serde(default)]
        message: String,
    },
    ShowAlert {
        alert_id: String,
    },
    CloseAlert {
        alert_id: String,
    },
    ProcedureReturnsEnabled,
    StageColorSampled {
        x: f32,
        y: f32,
        width: usize,
        height: usize,
        rgba: [u8; 4],
        pixels: Vec<u8>,
        selected: bool,
    },
    StageEyedropperEnded,
    AudioSupportChanged {
        supported: bool,
    },
    SoundPreviewEnded,
    SoundRecorderOpened,
    SoundRecorderReady {
        sample_rate: u32,
    },
    SoundRecorderError {
        message: String,
    },
    SoundRecorderLevel {
        level: f32,
    },
    SoundRecorderStopped {
        samples: Vec<f32>,
        levels: Vec<f32>,
        sample_rate: u32,
        trim_start: f64,
        trim_end: f64,
    },
    SoundRecorderPlaybackEnded,
    SoundRecorderEncoded {
        name: String,
        wav: Vec<u8>,
    },
    TargetsUpdate {
        targets: Vec<Target>,
        editing_target: Option<TargetId>,
    },
    EditingTargetPosition {
        target: TargetId,
        x: f64,
        y: f64,
        direction: f64,
    },
    WorkspaceUpdate {
        target: TargetId,
        xml: String,
    },
    WorkspaceBinary {
        target: TargetId,
        data: Vec<u8>,
    },
    RunningChanged {
        running: bool,
    },
    TurboModeChanged {
        enabled: bool,
    },
    FramerateChanged {
        fps: f64,
    },
    InterpolationChanged {
        enabled: bool,
    },
    HighQualityPenChanged {
        enabled: bool,
    },
    StageSizeChanged {
        width: u32,
        height: u32,
    },
    CompilerOptionsChanged {
        enabled: bool,
        warp_timer: bool,
    },
    RuntimeOptionsChanged {
        fencing: bool,
        misc_limits: bool,
        max_clones: Option<f64>,
    },
    ToolboxUpdate {
        target: Option<TargetId>,
        xml: String,
        blocks_json: String,
    },
    ExtensionAdded {
        id: String,
        category_json: String,
    },
    BlocksInfoUpdate {
        id: String,
        category_json: String,
    },
    MonitorsUpdate {
        monitors_json: String,
    },
    ScriptGlow {
        id: String,
        active: bool,
    },
    BlockGlow {
        id: String,
        active: bool,
    },
    VisualReport {
        id: String,
        value: String,
    },
    CostumeAsset {
        target: TargetId,
        index: usize,
        asset_id: String,
        data_url: String,
    },
    CostumeThumbnail {
        target: TargetId,
        index: usize,
        /// The asset the raster was rendered from. A reply whose asset no longer matches the
        /// costume at `index` is dropped, so a stale frame can never paint the next costume.
        #[serde(default)]
        asset_id: String,
        /// `Some` with the RGBA raster, or `None` for a failure reply (nothing to paint; stop
        /// re-requesting the asset). The raster is `width × height × 4` straight-alpha RGBA and is
        /// shared, so carrying it through `apply` is a pointer move.
        image: Option<std::sync::Arc<ThumbnailImage>>,
    },
    SoundSamples {
        target: TargetId,
        index: usize,
        asset_id: String,
        sample_rate: u32,
        channels: Vec<Vec<f32>>,
    },
    ProjectSaved {
        #[serde(default)]
        bytes: Vec<u8>,
    },
    ProjectLoadError {
        #[serde(default)]
        kind: ProjectLoadErrorKind,
        #[serde(default)]
        message: String,
        #[serde(default)]
        more_url: Option<String>,
    },
    Error {
        message: String,
        #[serde(default)]
        operation: Option<String>,
    },
    /// サウンド編集用の PCM データ。`getSoundBuffer` 要求への応答。
    /// samples はモノラル（scratch-vm の AudioBuffer の 0 チャンネル）。
    SoundData {
        target: TargetId,
        index: usize,
        name: String,
        samples: Vec<f32>,
        rate: u32,
        /// AudioBuffer.numberOfChannels（1 = モノラル、2 = ステレオ）
        channels: u32,
        /// サウンドアセットのバイト数（WAV ファイル全体）
        size: usize,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectLoadErrorKind {
    #[default]
    Invalid,
    Unshared,
    Legal,
}

/// エディタの状態。各 UI モジュールはこれを読み書きする。
pub struct AppState {
    pub tab: EditorTab,
    pub stage_size: StageSizeMode,
    /// プロジェクトのステージ解像度。ステージの表示倍率の計算に使う。
    pub custom_stage_size: StageSize,
    /// `?scale=`（`lib/screen-utils.js:8,57-62`）: 全画面ステージの最大幅を
    /// `scale × customStageSize.width` で制限する。未指定は `None`。
    pub max_scale: Option<f32>,
    pub fullscreen: bool,
    /// プレイヤー専用モード（`isPlayerOnly`）。埋め込みモードでも true。
    pub player_only: bool,
    /// 埋め込みモード（`isEmbedded`、`?embed` / `#embed` / `embed.html`）。
    pub embedded: bool,
    /// 埋め込みモードで設定ボタンを出すか（`?settings-button`）。
    pub settings_button: bool,
    /// `?fullscreen-background=` で指定された全画面背景色（RGBA）。
    pub fullscreen_background: Option<[u8; 4]>,
    /// プロジェクトに変更があるか（未保存確認に使う）。
    pub project_changed: bool,
    /// プレイヤー / 埋め込みで一度でもプロジェクトを開始したか（緑の旗オーバーレイ制御）。
    pub has_started: bool,
    pub project_title: String,
    pub is_default_title: bool,
    pub project_id: Option<String>,
    pub author_username: Option<String>,
    pub author_id: Option<String>,
    pub author_thumbnail: Option<String>,
    pub instructions: String,
    pub credits: String,
    pub has_cloud_variables: bool,
    pub cloud_host: Option<String>,
    pub featured_projects: Vec<FeaturedProject>,
    pub featured_projects_loaded: bool,
    pub featured_projects_done: bool,
    pub username: String,
    pub procedure_returns_enabled: bool,
    pub deleted_asset_kind: Option<String>,
    pub cloud_variables_enabled: bool,
    pub can_use_cloud_variables: bool,
    pub fs_access_available: bool,
    pub fs_handle_name: Option<String>,
    pub compile_errors: Vec<CompileError>,
    pub pixel_test_mode: bool,
    pub audio_supported: bool,
    pub gui_dark: Option<bool>,
    pub blocks_theme: Option<String>,
    pub accent: Option<String>,
    pub addon_settings: Option<AddonSettingsRequest>,
    pub running: bool,
    pub turbo: bool,
    pub targets: Vec<Target>,
    pub editing_target: Option<TargetId>,
    /// ステージ（scratch-render の canvas）を置く領域。論理ピクセル、ウィンドウ左上原点。
    /// rw-app が毎フレーム書き込み、rw-bridge が DOM の canvas 位置に反映する。
    pub stage_rect: Option<[f32; 4]>,
    /// サムネイルの RGBA ピクセル。`(target id, costume index)` をキーにする。
    /// `Event::CostumeThumbnail` で届いたものを保持し、rw-gui がテクスチャにする。
    /// 失敗応答は `image: None`（同じアセットを再要求しないため）。
    pub costume_thumbnails: std::collections::HashMap<(TargetId, usize), CostumeThumbnail>,
    /// サムネイル変更世代（`(ptr, len)` ABA 問題を回避する単調増加カウンター）。
    pub costume_thumbnail_gen: std::collections::HashMap<(TargetId, usize), u64>,
    /// プロジェクト読込ごとに増加する世代（`thumbnails.rs` のキャッシュ全破棄トリガー）。
    pub thumbnail_project_gen: u64,
    pub next_thumbnail_gen: u64,
    /// Project fonts managed by TurboWarp's fontManager (synced via `Event::CostumeFontsChanged`).
    pub costume_fonts: Vec<CostumeFont>,
    /// 新規追加されたサウンド（ライブラリ/サプライズ/アップロード/録音）を次の TargetsUpdate で自動選択する。
    pub select_last_sound_on_next_update: bool,
    /// モーダル・ライブラリ・ローダー・アラートの状態。描画は `rw_gui::modals`。
    /// 他のクレートは `state.modals.open(..)` などで開くだけでよい。
    pub modals: Modals,
    /// ブロックドラッグ中かどうか（クロススプライト DnD のドロップ先ハイライト用）。
    pub dragging_block: bool,
    /// 今フレームのスプライト / ステージタイルの矩形（`rw-gui` が登録し、`rw-blocks` がドロップ判定する）。
    pub block_drop_targets: Vec<(TargetId, [f32; 4])>,
    /// The destination of this frame's block share, consumed by the target pane.
    pub block_drop_feedback: Option<TargetId>,
    /// HTTP 404 (Unshared) / 451 (Legal) プロジェクト読込エラー状態。
    pub project_load_error: Option<(ProjectLoadErrorKind, Option<String>)>,
    /// プレイヤー文書（`isHomepage`）でプロジェクト読み込みが失敗したときのメッセージ。
    ///
    /// TurboWarp はこの失敗を React のエラーバウンダリで受け取り、ステージの位置に
    /// `CrashMessage`（"Oops! Something went wrong." + Reload、`components/crash-message/*`）
    /// を出す（`containers/gui.jsx:79-91` + `containers/error-boundary.jsx:78-84`）。
    /// エディターの "Could not load project" モーダル（sb3fix / View Restore Points、
    /// `components/tw-invalid-project-modal/*`）は別の画面。
    pub player_document_error: Option<String>,
    /// `ProjectInput` が表示する要求中のプロジェクト ID。読み込みが成功する前
    /// （unshared / legal）でも TurboWarp は入力欄に `…/projects/<id>` を出す
    /// （`project-input.jsx:93-95` はルート由来の `projectState.projectId` を出す）。
    pub requested_project_id: Option<String>,
    /// Currently connected hardware/BLE extension IDs (`microbit`, `ev3`, `boost`, `wedo2`, `gdxfor`).
    pub connected_peripherals: std::collections::BTreeSet<String>,
    /// Category ID to scroll to & select in `rw-blocks` once present in the toolbox (`"*"` = next added extension).
    pub pending_select_category: Option<String>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            tab: EditorTab::default(),
            stage_size: StageSizeMode::default(),
            custom_stage_size: StageSize::default(),
            max_scale: None,
            fullscreen: false,
            player_only: false,
            embedded: false,
            settings_button: false,
            fullscreen_background: None,
            project_changed: false,
            has_started: false,
            project_title: String::new(),
            is_default_title: false,
            project_id: None,
            author_username: None,
            author_id: None,
            author_thumbnail: None,
            instructions: String::new(),
            credits: String::new(),
            has_cloud_variables: false,
            cloud_host: None,
            featured_projects: Vec::new(),
            featured_projects_loaded: false,
            featured_projects_done: false,
            username: String::new(),
            procedure_returns_enabled: false,
            deleted_asset_kind: None,
            cloud_variables_enabled: false,
            can_use_cloud_variables: false,
            fs_access_available: false,
            fs_handle_name: None,
            compile_errors: Vec::new(),
            pixel_test_mode: false,
            audio_supported: true,
            gui_dark: None,
            blocks_theme: None,
            accent: None,
            addon_settings: None,
            running: false,
            turbo: false,
            targets: Vec::new(),
            editing_target: None,
            stage_rect: None,
            costume_thumbnails: std::collections::HashMap::new(),
            costume_thumbnail_gen: std::collections::HashMap::new(),
            thumbnail_project_gen: 0,
            next_thumbnail_gen: 0,
            costume_fonts: Vec::new(),
            select_last_sound_on_next_update: false,
            modals: Modals::default(),
            dragging_block: false,
            block_drop_targets: Vec::new(),
            block_drop_feedback: None,
            project_load_error: None,
            player_document_error: None,
            requested_project_id: None,
            connected_peripherals: std::collections::BTreeSet::new(),
            pending_select_category: None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum AddonSettingsRequest {
    All,
    Addon(String),
}

impl AppState {
    pub fn editing(&self) -> Option<&Target> {
        let id = self.editing_target.as_ref()?;
        self.targets.iter().find(|t| &t.id == id)
    }

    /// Keep the retained costume rasters under a byte budget.
    ///
    /// Every target can hold one thumbnail per costume, and a 1024px vector raster is 4 MiB, so a
    /// project with many large costumes would otherwise keep tens of megabytes of RGBA alive. Only
    /// *cold* entries are dropped: the newest generations (the ones a tile is painting right now)
    /// are exempt, and if the budget still cannot be met the cache is left over budget rather than
    /// evicting something that is on screen — the same rule the texture loader's LRU follows.
    fn trim_thumbnail_bytes(&mut self) {
        /// Rasters retained outside the texture cache. One screenful of 32 px tiles at 4× zoom is
        /// a couple of MiB, so this holds every costume of a few-hundred-sprite project.
        const MAX_RETAINED_BYTES: usize = 48 * 1024 * 1024;
        /// The newest generations that are never victims (one per visible tile plus slack).
        const KEEP_NEWEST: usize = 256;
        let total: usize = self
            .costume_thumbnails
            .values()
            .filter_map(|thumbnail| thumbnail.image.as_ref())
            .map(|image| image.rgba.len())
            .sum();
        if total <= MAX_RETAINED_BYTES {
            return;
        }
        let mut cold: Vec<(u64, usize, (TargetId, usize))> = self
            .costume_thumbnails
            .iter()
            .filter_map(|(key, thumbnail)| {
                let len = thumbnail.image.as_ref()?.rgba.len();
                let generation = self.costume_thumbnail_gen.get(key).copied().unwrap_or(0);
                (len > 0).then_some((generation, len, key.clone()))
            })
            .collect();
        // Oldest generation first: that is the scroll-back, not what is on screen. The newest
        // `KEEP_NEWEST` entries are never victims, so a tile being painted is never evicted and
        // the loop always terminates.
        cold.sort_by_key(|(generation, _, _)| *generation);
        let cold_len = cold.len().saturating_sub(KEEP_NEWEST);
        let excess = total - MAX_RETAINED_BYTES;
        let mut freed = 0usize;
        let mut victims = Vec::new();
        for (_, len, key) in cold.into_iter().take(cold_len) {
            if freed >= excess {
                break;
            }
            freed += len;
            victims.push(key);
        }
        for key in victims {
            // Removal (not `image = None`) is the "never asked yet" state, so the tile requests
            // its raster again when it is painted instead of being treated as a failed asset.
            self.costume_thumbnails.remove(&key);
            self.costume_thumbnail_gen.remove(&key);
        }
    }

    /// Drop on the other target under the pointer, as in
    /// reference/scratch-gui/src/containers/target-pane.jsx:163–166.
    pub fn block_drop_target_at(&self, [x, y]: [f32; 2]) -> Option<&TargetId> {
        self.block_drop_targets
            .iter()
            .find(|(id, [left, top, right, bottom])| {
                Some(id) != self.editing_target.as_ref()
                    && *left <= x
                    && x < *right
                    && *top <= y
                    && y < *bottom
            })
            .map(|(id, _)| id)
    }

    /// ランタイムからの通知を状態に反映する。UI 固有の処理は各モジュールで行う。
    pub fn apply(&mut self, ev: &Event) {
        match ev {
            Event::ProjectLoaded => {
                self.costume_thumbnails.clear();
                self.costume_thumbnail_gen.clear();
                self.thumbnail_project_gen = self.thumbnail_project_gen.wrapping_add(1);
                self.select_last_sound_on_next_update = false;
                self.project_changed = false;
                self.compile_errors.clear();
                self.modals.hide_loader();
                self.procedure_returns_enabled = false;
                self.deleted_asset_kind = None;
                self.pending_select_category = None;
                self.has_started = !self.player_only && !self.embedded;
                self.project_load_error = None;
                self.player_document_error = None;
            }
            Event::ProjectLoadError {
                kind,
                message,
                more_url,
            } => {
                self.modals.hide_loader();
                match kind {
                    ProjectLoadErrorKind::Invalid => {
                        // プレイヤー文書では `containers/gui.jsx:79-91` が既知でないエラーを
                        // そのまま投げ、`containers/error-boundary.jsx` の `CrashMessage` が
                        // ステージの位置に出る。エディターだけが "Could not load project"
                        // モーダル（sb3fix / View Restore Points）を出す。
                        if self.player_only && !self.embedded {
                            self.player_document_error = Some(message.clone());
                        } else {
                            self.modals.show_invalid_project(message.clone());
                        }
                    }
                    ProjectLoadErrorKind::Unshared | ProjectLoadErrorKind::Legal => {
                        self.project_load_error = Some((*kind, more_url.clone()));
                    }
                }
            }
            Event::CostumeFontsChanged { fonts } => {
                self.costume_fonts.clone_from(fonts);
            }
            Event::ProjectChanged => self.project_changed = true,
            Event::ProjectSaved { .. } => {
                self.project_changed = false;
                self.modals.show_standard_alert("twSaveToDiskSuccess");
            }
            Event::ProjectMetadata {
                title,
                project_id,
                is_default,
                author_username,
                author_id,
                author_thumbnail,
                instructions,
                credits,
            } => {
                self.project_title.clone_from(title);
                self.project_id.clone_from(project_id);
                // メタデータ（読み込み）が ID を返したらルート由来の要求 ID は不要。
                if project_id.is_some() {
                    self.requested_project_id = None;
                }
                if let Some(default_flag) = is_default {
                    self.is_default_title = *default_flag;
                } else {
                    self.is_default_title = title.is_empty() || title == "Project";
                }
                let has_scratch_id = project_id
                    .as_deref()
                    .is_some_and(|id| !id.is_empty() && id != "0");
                if has_scratch_id {
                    self.author_username.clone_from(author_username);
                    self.author_id.clone_from(author_id);
                    self.author_thumbnail.clone_from(author_thumbnail);
                    self.instructions.clone_from(instructions);
                    self.credits.clone_from(credits);
                } else {
                    self.author_username = None;
                    self.author_id = None;
                    self.author_thumbnail = None;
                    self.instructions.clear();
                    self.credits.clear();
                }
            }
            Event::HasCloudVariablesChanged {
                has_cloud_variables,
            } => {
                self.has_cloud_variables = *has_cloud_variables;
            }
            Event::FeaturedProjectsLoaded {
                projects,
                offset,
                done,
            } => {
                if *offset == 0 {
                    self.featured_projects.clone_from(projects);
                } else {
                    for project in projects {
                        if !self.featured_projects.iter().any(|p| p.id == project.id) {
                            self.featured_projects.push(project.clone());
                        }
                    }
                }
                self.featured_projects_loaded = true;
                self.featured_projects_done = *done;
            }
            Event::RouteChanged {
                player_only,
                fullscreen,
                ..
            } => {
                if !self.embedded {
                    self.player_only = *player_only;
                    self.fullscreen = *fullscreen;
                    if !*player_only {
                        self.has_started = true;
                        // 「See inside」でエディターへ移ったらプレイヤー文書の
                        // クラッシュ面は残さない。
                        self.player_document_error = None;
                    }
                }
            }
            Event::UsernameChanged { username } => self.username.clone_from(username),
            Event::OpenUsernameModal { must_change } => {
                let current = self.username.clone();
                self.modals.show_username(&current, *must_change);
            }
            Event::CloudVariablesChanged {
                enabled,
                available,
                cloud_host,
            } => {
                self.cloud_variables_enabled = *enabled;
                if let Some(avail) = available {
                    self.can_use_cloud_variables = *avail;
                }
                self.cloud_host.clone_from(cloud_host);
            }
            Event::DeletionChanged { kind } => self.deleted_asset_kind.clone_from(kind),
            Event::SecurityManagerPrompt {
                id,
                kind,
                url,
                name,
                unsandboxed,
                can_change_unsandboxed,
            } => {
                self.modals.show_security_manager(SecurityManagerState {
                    id: *id,
                    kind: *kind,
                    url: url.clone(),
                    name: name.clone(),
                    unsandboxed: *unsandboxed,
                    can_change_unsandboxed: *can_change_unsandboxed,
                    opened_at: None,
                });
            }
            Event::SecurityManagerClose { id } => {
                self.modals.close_security_manager(*id);
            }
            Event::UnknownPlatformPrompt { id, name, url } => {
                self.modals
                    .show_unknown_platform(*id, name.clone(), url.clone());
            }
            Event::UnknownPlatformClose { id } => {
                self.modals.close_unknown_platform(*id);
            }
            Event::ProjectLoadStart { creating, remote } => {
                // 新しい読み込みは前回の失敗表示を消す（TurboWarp は新しいエラーが
                // 来るまで前の画面を残さない）。
                self.player_document_error = None;
                if !self.pixel_test_mode {
                    let title = if *creating {
                        LoaderTitle::CreatingProject
                    } else {
                        LoaderTitle::LoadingProject
                    };
                    self.modals.show_loader(title, "", 0.0);
                    self.modals.loader.remote = *remote;
                }
            }
            Event::ProjectLoadEnd => {
                self.modals.hide_loader();
            }
            Event::ExtensionLoadError { message } => {
                self.pending_select_category = None;
                self.modals
                    .alert(Alert::warn(format!("Could not load extension: {message}")));
            }
            Event::AssetProgress { loaded, total } => {
                if self.modals.loader.visible {
                    // scratch-gui components/loader/loader.jsx:75-93.
                    self.modals.loader.progress = if *total == 0 {
                        0.0
                    } else {
                        (*loaded as f32 / *total as f32).clamp(0.0, 1.0)
                    };
                    self.modals.loader.asset_counts = (*total > 0).then_some((*loaded, *total));
                }
            }
            Event::CompileError { sprite, error } => {
                let entry = CompileError {
                    sprite: sprite.clone(),
                    error: error.clone(),
                };
                if self.compile_errors.len() < 100 && !self.compile_errors.contains(&entry) {
                    self.compile_errors.push(entry);
                }
            }
            Event::ClearCompileErrors => {
                self.compile_errors.clear();
            }
            Event::FileSystemAccessChanged {
                available,
                handle_name,
            } => {
                self.fs_access_available = *available;
                self.fs_handle_name.clone_from(handle_name);
            }
            Event::WindowFullscreenChanged { fullscreen } => {
                self.fullscreen = *fullscreen;
            }
            Event::Error { message, operation } => {
                let op = operation.as_deref().unwrap_or("");
                // A failed project load must not leave the UI's per-asset retry cap latched from
                // the previous attempt: the next load starts from a clean slate.
                if matches!(
                    op,
                    "Load project file"
                        | "Drop project file"
                        | "restorePoints.load"
                        | "Load project document"
                        | "loadProject"
                        | "loadProjectUrl"
                        | "loadProjectId"
                        | "Load initial project"
                        | "Load browser project"
                        | "Load project ID"
                        | "Load project URL"
                ) {
                    self.thumbnail_project_gen = self.thumbnail_project_gen.wrapping_add(1);
                }
                // `lib/sb-file-uploader-hoc.jsx:335-344`: a *file upload* that scratch-vm rejects
                // dispatches `openInvalidProjectModal`, which renders the sb3fix dialog. Every other
                // load path in TurboWarp (`lib/project-fetcher-hoc.jsx:152-155` → `onError`, and
                // `lib/tw-project-meta-fetcher-hoc.jsx` for metadata) throws instead, and
                // `containers/gui.jsx:79-91` rethrows anything that is not a friendly unshared /
                // legal load error, so `containers/error-boundary.jsx:78-84` shows the crash screen.
                if matches!(
                    op,
                    "Load project file" | "Drop project file" | "restorePoints.load"
                ) {
                    self.modals.hide_loader();
                    // プレイヤー文書（`isHomepage`）は `?project_url=` の失敗も
                    // React のエラーバウンダリで受けるので、ステージの位置に
                    // `CrashMessage` を出す（`containers/gui.jsx:79-91`）。
                    // エディターだけが "Could not load project" モーダルを出す。
                    if self.player_only && !self.embedded {
                        self.player_document_error = Some(message.clone());
                    } else {
                        self.modals.show_invalid_project(message.clone());
                    }
                } else if matches!(
                    op,
                    // The `enqueue` names `web/host.js` uses for a document load (`start`) and the
                    // one `loadProject` emits itself, so a failure before or inside the loader takes
                    // the same path.
                    "Load project document"
                        | "loadProject"
                        | "loadProjectUrl"
                        | "loadProjectId"
                        | "Load initial project"
                        // Back/Forward onto an id or `?project_url=` (`applyBrowserRoute`).
                        | "Load browser project"
                        | "Load project ID"
                        | "Load project URL"
                ) {
                    // A project *document* (`?project_url=`, a trampoline id, the URL route) that
                    // fails for any reason other than the two friendly load errors is rethrown by
                    // `containers/gui.jsx:79-91` and caught by `containers/error-boundary.jsx:78-84`.
                    // There is no sb3fix dialog on that path.
                    self.modals.hide_loader();
                    self.modals.close_all();
                    self.project_load_error = None;
                    // `containers/error-boundary.jsx:51-69`: the screen renders `formatErrorMessage`,
                    // not the bare error, so the monospace paragraph keeps its `Component stack:`
                    // continuation and the body stays the reference height.
                    capture_crash(format_crash_message(&message));
                } else if matches!(
                    op,
                    "saveProject" | "tw.saveToHandle" | "tw.saveAsNew" | "tw.smartSave"
                ) {
                    self.modals.show_standard_alert("savingError");
                } else {
                    self.modals.alert(Alert::warn(message.clone()));
                }
            }
            Event::ProcedureReturnsEnabled => self.procedure_returns_enabled = true,
            Event::AudioSupportChanged { supported } => self.audio_supported = *supported,
            Event::SoundPreviewEnded => {
                self.modals.library.playing = None;
                self.modals.library.playing_started_at = None;
            }
            Event::SoundRecorderOpened => {
                self.modals.recorder = SoundRecorderState::default();
                self.modals.open(ModalKind::SoundRecorder);
            }
            Event::SoundRecorderReady { sample_rate } => {
                let recorder = &mut self.modals.recorder;
                recorder.ready = true;
                recorder.sample_rate = *sample_rate;
                recorder.error = None;
            }
            Event::SoundRecorderError { message } => {
                self.modals.recorder.error = Some(message.clone());
            }
            Event::SoundRecorderLevel { level } => {
                let recorder = &mut self.modals.recorder;
                recorder.level = *level;
                if recorder.recording {
                    recorder.live_levels.push(*level);
                }
            }
            Event::SoundRecorderStopped {
                samples,
                levels,
                sample_rate,
                trim_start,
                trim_end,
            } => {
                let recorder = &mut self.modals.recorder;
                recorder.recording = false;
                recorder.playing = false;
                recorder.playhead = None;
                recorder.playback_started_at = None;
                if samples.is_empty() || levels.is_empty() {
                    recorder.has_samples = false;
                    recorder.live_levels.clear();
                    recorder.levels.clear();
                    recorder.sample_count = 0;
                    recorder.trim_start = 0.0;
                    recorder.trim_end = 1.0;
                } else {
                    recorder.has_samples = true;
                    recorder.levels.clone_from(levels);
                    recorder.sample_rate = *sample_rate;
                    recorder.sample_count = samples.len();
                    recorder.trim_start = *trim_start;
                    recorder.trim_end = *trim_end;
                }
            }
            Event::SoundRecorderPlaybackEnded => {
                let recorder = &mut self.modals.recorder;
                recorder.playing = false;
                recorder.playhead = None;
                recorder.playback_started_at = None;
            }
            Event::SoundRecorderEncoded { .. } => {
                self.modals.recorder.encoding = false;
                if self.modals.top() == Some(ModalKind::SoundRecorder) {
                    self.modals.close();
                    self.tab = EditorTab::Sounds;
                }
            }
            Event::RestorePointsUpdated {
                points,
                interval_minutes,
                total_size,
            } => {
                let rp = &mut self.modals.restore_points;
                rp.points.clone_from(points);
                rp.interval_minutes = *interval_minutes;
                rp.total_size = *total_size;
                rp.loading = false;
                rp.error = None;
                rp.thumbnails
                    .retain(|id, _| points.iter().any(|p| p.id == *id));
            }
            Event::RestorePointThumbnail { id, png } => {
                let entry = match png {
                    Some(bytes) if !bytes.is_empty() => RestorePointThumbnail::Ready(bytes.clone()),
                    _ => RestorePointThumbnail::Error,
                };
                self.modals.restore_points.thumbnails.insert(*id, entry);
            }
            Event::RestorePointsError { message } => {
                self.modals.restore_points.loading = false;
                self.modals.restore_points.error = Some(message.clone());
            }
            Event::RestorePointExported { id } => {
                self.modals.restore_points.exporting.retain(|&x| x != *id);
            }
            Event::RestorePointStatus { status } => match status.as_str() {
                "creating" => self.modals.show_standard_alert("twCreatingRestorePoint"),
                "success" => self.modals.show_standard_alert("twRestorePointSuccess"),
                "error" => self.modals.show_standard_alert("twRestorePointError"),
                _ => {}
            },
            Event::PeripheralConnectionLost { extension_id } => {
                self.connected_peripherals.remove(extension_id);
                self.modals.show_extension_alert(extension_id);
            }
            Event::PeripheralListUpdate { peripherals } => {
                let conn = &mut self.modals.connection;
                conn.peripherals.clone_from(peripherals);
                if conn.phase == ConnectionPhase::AutoPressButton
                    && conn.pending_auto_connect_id.is_none()
                    && let Some(first) = peripherals.first()
                {
                    conn.pending_auto_connect_id = Some(first.peripheral_id.clone());
                }
            }
            Event::PeripheralConnected {
                connected_extensions,
            } => {
                self.connected_peripherals = connected_extensions.iter().cloned().collect();
                if !self.modals.connection.extension_id.is_empty() {
                    self.connected_peripherals
                        .insert(self.modals.connection.extension_id.clone());
                }
                if self.modals.is_open(ModalKind::Connection) {
                    self.modals.connection.phase = ConnectionPhase::Connected;
                    self.modals.connection.scanning = false;
                    self.modals.connection.pending_auto_connect_id = None;
                }
            }
            Event::PeripheralDisconnected {
                connected_extensions,
            } => {
                self.connected_peripherals = connected_extensions.iter().cloned().collect();
            }
            Event::PeripheralScanTimeout => {
                let conn = &mut self.modals.connection;
                conn.scanning = false;
                if conn.use_auto_scan {
                    conn.phase = ConnectionPhase::AutoNotFound;
                } else {
                    conn.peripherals.clear();
                }
            }
            Event::PeripheralRequestError { message } => {
                let conn = &mut self.modals.connection;
                conn.last_error = (!message.is_empty()).then(|| message.clone());
                conn.scanning = false;
                conn.pending_auto_connect_id = None;
                match conn.phase {
                    ConnectionPhase::Scanning
                    | ConnectionPhase::AutoPreScan
                    | ConnectionPhase::AutoPressButton
                    | ConnectionPhase::AutoNotFound
                    | ConnectionPhase::Unavailable => {
                        conn.phase = ConnectionPhase::Unavailable;
                    }
                    ConnectionPhase::Connecting
                    | ConnectionPhase::Connected
                    | ConnectionPhase::Error => {
                        conn.phase = ConnectionPhase::Error;
                    }
                }
            }
            Event::ShowAlert { alert_id } => {
                self.modals.show_standard_alert(alert_id);
            }
            Event::CloseAlert { alert_id } => {
                self.modals.close_alerts_with_id(alert_id);
            }
            Event::FramerateChanged { fps } => self.modals.settings.framerate = *fps as f32,
            Event::InterpolationChanged { enabled } => {
                self.modals.settings.interpolation = *enabled;
            }
            Event::HighQualityPenChanged { enabled } => {
                self.modals.settings.high_quality_pen = *enabled;
            }
            Event::CompilerOptionsChanged {
                enabled,
                warp_timer,
            } => {
                self.modals.settings.disable_compiler = !*enabled;
                self.modals.settings.warp_timer = *warp_timer;
            }
            Event::RuntimeOptionsChanged {
                fencing,
                misc_limits,
                max_clones,
            } => {
                self.modals.settings.remove_fencing = !*fencing;
                self.modals.settings.remove_misc_limits = !*misc_limits;
                self.modals.settings.infinite_clones = max_clones.is_none();
            }
            Event::StageSizeChanged { width, height } => {
                self.custom_stage_size = StageSize {
                    width: *width as f32,
                    height: *height as f32,
                };
                self.modals.settings.stage_width = *width as i32;
                self.modals.settings.stage_height = *height as i32;
                self.modals.settings.stage_width_text = width.to_string();
                self.modals.settings.stage_height_text = height.to_string();
            }
            Event::TargetsUpdate {
                targets,
                editing_target,
            } => {
                if !self.costume_thumbnails.is_empty() {
                    let next_by_id: HashMap<&str, &Target> =
                        targets.iter().map(|t| (t.id.as_str(), t)).collect();
                    let prev_by_id: HashMap<&str, &Target> =
                        self.targets.iter().map(|t| (t.id.as_str(), t)).collect();
                    fn costume_asset<'a>(
                        map: &HashMap<&str, &'a Target>,
                        id: &str,
                        index: usize,
                    ) -> Option<&'a str> {
                        map.get(id)
                            .and_then(|target| target.costumes.get(index))
                            .map(|costume| costume.asset_id.as_str())
                    }
                    self.costume_thumbnails.retain(|(id, index), _| {
                        let next = costume_asset(&next_by_id, id, *index);
                        next.is_some() && costume_asset(&prev_by_id, id, *index) == next
                    });
                    self.costume_thumbnail_gen
                        .retain(|key, _| self.costume_thumbnails.contains_key(key));
                }
                self.targets = targets.clone();
                self.editing_target = editing_target.clone();
            }
            Event::EditingTargetPosition {
                target,
                x,
                y,
                direction,
            } => {
                if self.editing_target.as_ref() == Some(target)
                    && let Some(sprite) =
                        self.targets.iter_mut().find(|sprite| &sprite.id == target)
                {
                    sprite.x = *x;
                    sprite.y = *y;
                    sprite.direction = *direction;
                }
            }
            Event::RunningChanged { running } => {
                self.running = *running;
                if *running {
                    self.has_started = true;
                }
            }
            Event::TurboModeChanged { enabled } => self.turbo = *enabled,
            Event::CostumeThumbnail {
                target,
                index,
                asset_id,
                image,
            } => {
                let current_asset = self
                    .targets
                    .iter()
                    .find(|t| t.id == *target)
                    .and_then(|t| t.costumes.get(*index))
                    .map(|costume| costume.asset_id.as_str());
                // JSON events (this one among them) are polled before the binary queue, so a
                // stale reply can arrive after the costume index was reused. Only apply it to the
                // asset it was rendered from.
                if current_asset.is_some_and(|current| current == asset_id) {
                    let key = (target.clone(), *index);
                    // A failure reply stores `None` so the tile stops asking for a broken asset.
                    // An invalid raster is a failure too: storing it would latch the tile blank
                    // and stop it from ever asking again.
                    let image = image
                        .as_ref()
                        .filter(|image| image.valid_len().is_some())
                        .cloned();
                    // A failure for an asset that already has a good raster must not erase it: a
                    // later, smaller-bucket request can fail after the sharp one succeeded.
                    let erased = image.is_none()
                        && self.costume_thumbnails.get(&key).is_some_and(|existing| {
                            existing.asset_id == *asset_id && existing.image.is_some()
                        });
                    if !erased {
                        self.next_thumbnail_gen = self.next_thumbnail_gen.wrapping_add(1);
                        self.costume_thumbnail_gen
                            .insert(key.clone(), self.next_thumbnail_gen);
                        self.costume_thumbnails.insert(
                            key,
                            CostumeThumbnail {
                                asset_id: asset_id.clone(),
                                image,
                            },
                        );
                        self.trim_thumbnail_bytes();
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target_with_costume(id: &str, asset_id: &str) -> Target {
        Target {
            id: id.into(),
            name: "Sprite".into(),
            is_stage: false,
            costumes: vec![Costume {
                name: "costume1".into(),
                asset_id: asset_id.into(),
                data_format: "svg".into(),
                ..Default::default()
            }],
            current_costume: 0,
            ..Default::default()
        }
    }

    fn raster(width: u32, height: u32) -> ThumbnailImage {
        ThumbnailImage {
            width,
            height,
            rgba: vec![0u8; (width * height * 4) as usize].into(),
        }
    }

    #[test]
    fn costume_thumbnail_replies_are_validated_and_asset_checked() {
        let mut state = AppState::default();
        state.targets = vec![target_with_costume("s", "asset-a")];

        // A reply for the wrong asset (the index was reused) is dropped.
        state.apply(&Event::CostumeThumbnail {
            target: "s".into(),
            index: 0,
            asset_id: "asset-b".into(),
            image: Some(std::sync::Arc::new(raster(2, 2))),
        });
        assert!(!state.costume_thumbnails.contains_key(&("s".to_string(), 0)));

        // A failed reply is stored as no image, so the tile stops asking.
        state.apply(&Event::CostumeThumbnail {
            target: "s".into(),
            index: 0,
            asset_id: "asset-a".into(),
            image: None,
        });
        let stored = &state.costume_thumbnails[&("s".to_string(), 0)];
        assert_eq!(stored.asset_id, "asset-a");
        assert!(stored.image.is_none());

        // A raster whose byte count does not match its size is a failure, not a blank tile.
        state.apply(&Event::CostumeThumbnail {
            target: "s".into(),
            index: 0,
            asset_id: "asset-a".into(),
            image: Some(std::sync::Arc::new(ThumbnailImage {
                width: 4,
                height: 4,
                rgba: vec![0u8; 8].into(),
            })),
        });
        assert!(
            state.costume_thumbnails[&("s".to_string(), 0)]
                .image
                .is_none()
        );

        // A valid reply for the current asset is kept and shares its buffer.
        let image = std::sync::Arc::new(raster(2, 2));
        state.apply(&Event::CostumeThumbnail {
            target: "s".into(),
            index: 0,
            asset_id: "asset-a".into(),
            image: Some(image.clone()),
        });
        let stored = state.costume_thumbnails[&("s".to_string(), 0)]
            .image
            .as_ref()
            .expect("valid raster kept");
        assert!(std::sync::Arc::ptr_eq(stored, &image));
    }

    #[test]
    fn player_document_failures_use_the_crash_surface_not_the_editor_modal() {
        // `containers/gui.jsx:79-91` + `containers/error-boundary.jsx:78-84`: an unknown
        // load error in the player document becomes the in-stage CrashMessage; the editor
        // keeps the "Could not load project" modal (sb3fix / View Restore Points).
        let mut state = AppState {
            player_only: true,
            ..Default::default()
        };
        state.apply(&Event::ProjectLoadError {
            kind: ProjectLoadErrorKind::Invalid,
            message: "TypeError: Failed to fetch".into(),
            more_url: None,
        });
        assert_eq!(
            state.player_document_error.as_deref(),
            Some("TypeError: Failed to fetch")
        );
        assert!(
            !state.modals.any_modal_open(),
            "no editor modal in the player"
        );

        // A retry clears the previous surface, a successful load too.
        state.apply(&Event::ProjectLoadStart {
            creating: false,
            remote: false,
        });
        assert_eq!(state.player_document_error, None);
        state.player_document_error = Some("boom".into());
        state.apply(&Event::ProjectLoaded);
        assert_eq!(state.player_document_error, None);

        // The editor keeps the modal.
        let mut editor = AppState::default();
        editor.apply(&Event::ProjectLoadError {
            kind: ProjectLoadErrorKind::Invalid,
            message: "Corrupted zip".into(),
            more_url: None,
        });
        assert_eq!(editor.player_document_error, None);
        assert!(editor.modals.any_modal_open());

        // Embeds are a separate document with no page and keep the modal path too.
        let mut embed = AppState {
            player_only: true,
            embedded: true,
            ..Default::default()
        };
        embed.apply(&Event::ProjectLoadError {
            kind: ProjectLoadErrorKind::Invalid,
            message: "boom".into(),
            more_url: None,
        });
        assert_eq!(embed.player_document_error, None);
    }

    #[test]
    fn project_loaded_clears_deleted_asset_kind_and_pending_category() {
        let mut state = AppState::default();
        state.apply(&Event::DeletionChanged {
            kind: Some("sprite".into()),
        });
        state.pending_select_category = Some("pen".into());
        assert_eq!(state.deleted_asset_kind.as_deref(), Some("sprite"));

        state.apply(&Event::ProjectLoaded);
        assert_eq!(state.deleted_asset_kind, None);
        assert_eq!(state.pending_select_category, None);
    }

    #[test]
    fn peripheral_events_update_connection_modal_and_connected_set() {
        let mut state = AppState::default();
        state.modals.open_connection("boost", false, true);
        assert_eq!(state.modals.connection.phase, ConnectionPhase::AutoPreScan);

        state.modals.connection.phase = ConnectionPhase::AutoPressButton;
        state.apply(&Event::PeripheralListUpdate {
            peripherals: vec![PeripheralInfo {
                peripheral_id: "dev-1".into(),
                name: "LEGO Move Hub".into(),
                rssi: -45,
            }],
        });
        assert_eq!(
            state.modals.connection.pending_auto_connect_id.as_deref(),
            Some("dev-1")
        );

        state.apply(&Event::PeripheralConnected {
            connected_extensions: vec!["boost".into()],
        });
        assert!(state.connected_peripherals.contains("boost"));
        assert_eq!(state.modals.connection.phase, ConnectionPhase::Connected);

        state.apply(&Event::PeripheralConnectionLost {
            extension_id: "boost".into(),
        });
        assert!(!state.connected_peripherals.contains("boost"));
        assert!(state.modals.alerts.iter().any(|a| a.show_reconnect));
    }
}
