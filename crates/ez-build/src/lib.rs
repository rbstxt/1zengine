//! `.1z` から最適化した `.sb3` を作る。
//!
//! 出力は Stage とスプライト1つだけにする。旗が押されたら準備をし、タイマーを
//! 0に戻して曲を鳴らし、終わりの時刻まで「ペンを消す -> フレームの定義を呼ぶ」を繰り返す。
//! 描画は Render Queue を作らず、その場でペンにスタンプする。

mod builtins;
mod generate;
mod ir;
mod lower;
mod minimize;
mod outline;
mod shapes;
mod svgfix;
mod tint;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Cursor, Write as _};

use ez_file::EzFile;
use serde_json::{Map, Value, json};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use crate::generate::Gen;
use crate::lower::Lowerer;
use crate::shapes::{blank_svg, generated_costumes};
use crate::svgfix::expand_viewbox;

pub(crate) const BLANK_COSTUME_NAME: &str = "~blank";

/// ビルドの条件。
#[derive(Clone, Debug, Default)]
pub struct BuildOptions {
    /// スプライトの名前。なければプロジェクト名から決める。
    pub sprite_name: Option<String>,
}

/// ビルドの結果。
#[derive(Clone, Debug)]
pub struct BuildOutput {
    pub sb3: Vec<u8>,
    pub report: BuildReport,
}

/// ビルドの報告。
#[derive(Clone, Debug, Default)]
pub struct BuildReport {
    /// 出力したブロックの数。
    pub block_count: usize,
    /// 変数の数。
    pub variable_count: usize,
    /// リストの数。
    pub list_count: usize,
    /// 入力の `project.json` の大きさ。
    pub project_json_before: usize,
    /// 出力の `project.json` の大きさ。
    pub project_json_after: usize,
    /// 出力に入れた素材の数。
    pub asset_count: usize,
    /// 圧縮前の素材の大きさの合計。
    pub asset_bytes: usize,
    /// `.sb3` 全体の大きさ。
    pub compressed_size: usize,
    /// 消した素材の数。
    pub removed_asset_count: usize,
    /// 消した素材の大きさの合計。
    pub removed_asset_bytes: usize,
    /// 警告。
    pub warnings: Vec<String>,
}

/// ビルドできない理由。
#[derive(Clone, Debug)]
pub struct BuildError {
    pub message: String,
}

impl BuildError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for BuildError {}

fn size_text(bytes: usize) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1}MB", bytes as f64 / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{:.1}KB", bytes as f64 / 1_000.0)
    } else {
        format!("{bytes}B")
    }
}

fn top_counts_text(counts: &BTreeMap<String, usize>) -> String {
    let mut entries: Vec<(&String, &usize)> = counts.iter().collect();
    entries.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
    entries
        .into_iter()
        .take(5)
        .map(|(name, count)| format!("{name} {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

impl BuildReport {
    /// 書き出し結果を1行で示す。
    pub fn summary_line(&self) -> String {
        format!(
            "{} blocks, {} variables, {} lists, {} assets ({}), compressed {}",
            self.block_count,
            self.variable_count,
            self.list_count,
            self.asset_count,
            size_text(self.asset_bytes),
            size_text(self.compressed_size)
        )
    }
}

fn data_format(file: &str) -> Option<&'static str> {
    let ext = file.rsplit('.').next().unwrap_or("");
    match ext.to_ascii_lowercase().as_str() {
        "svg" => Some("svg"),
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpg"),
        _ => None,
    }
}

fn sound_format(file: &str) -> String {
    let ext = file.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "mp3" => "mp3".to_owned(),
        "wav" => "wav".to_owned(),
        other => other.to_owned(),
    }
}

/// PNG と JPEG の寸法を読んで、bitmapResolution を決める。
fn bitmap_resolution(bytes: &[u8], format: &str, size: [f64; 2]) -> f64 {
    if format == "svg" || size[0] <= 0.0 {
        return 1.0;
    }
    let width = match format {
        "png" => {
            if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
                u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as f64
            } else {
                0.0
            }
        }
        "jpg" => jpeg_width(bytes),
        _ => 0.0,
    };
    if width / size[0] >= 1.5 { 2.0 } else { 1.0 }
}

fn jpeg_width(bytes: &[u8]) -> f64 {
    let mut i = 2usize;
    while i + 9 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let height = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as f64;
            let width = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as f64;
            let _ = height;
            return width;
        }
        if i + 3 >= bytes.len() {
            break;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 {
            break;
        }
        i += 2 + len;
    }
    0.0
}

/// ブロックの ID の先頭に付ける 4 文字を、作品の中身から決める。
///
/// Scratch のエディターは、前に開いた作品のブロックを消す知らせを、次の作品を読み込んだあとに
/// 受け取ることがある。ID が重なると、新しい作品のブロックが消える。
fn block_id_prefix(project: &ez_core::Project, entries: &[AssetEntry]) -> String {
    let mut context = md5::Context::new();
    context.consume(project.to_json().unwrap_or_default());
    for entry in entries {
        context.consume(&entry.file_name);
    }
    let hash = context.compute();
    let value = hash[..4]
        .iter()
        .fold(0usize, |value, byte| value << 8 | usize::from(*byte));
    let first = 64usize.pow(3);
    crate::ir::short_id(first + value % (63 * first))
}

struct AssetEntry {
    file_name: String,
    bytes: Vec<u8>,
    stored: bool,
}

struct RenderedSound {
    wav: Vec<u8>,
    sample_rate: u32,
    frames: usize,
}

fn wav_rate_and_count(bytes: &[u8]) -> Option<(u32, usize)> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut offset = 12usize;
    let mut sample_rate = None;
    let mut block_align = None;
    let mut format_tag = None;
    let mut samples_per_block = None;
    let mut data_size = None;
    while offset.checked_add(8)? <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        let data = offset.checked_add(8)?;
        let end = data.checked_add(size)?;
        if end > bytes.len() {
            break;
        }
        if id == b"fmt " && size >= 16 {
            format_tag = Some(u16::from_le_bytes(bytes[data..data + 2].try_into().ok()?));
            sample_rate = Some(u32::from_le_bytes(
                bytes[data + 4..data + 8].try_into().ok()?,
            ));
            block_align =
                Some(u16::from_le_bytes(bytes[data + 12..data + 14].try_into().ok()?) as usize);
            if size >= 20 {
                samples_per_block =
                    Some(u16::from_le_bytes(bytes[data + 18..data + 20].try_into().ok()?) as usize);
            }
        } else if id == b"data" {
            data_size = Some(size);
        }
        offset = end.checked_add(size % 2)?;
    }
    let block_align = block_align?.max(1);
    let data_size = data_size?;
    let frames = if format_tag? == 0x0011 {
        (data_size / block_align).saturating_mul(samples_per_block?.max(1))
    } else {
        data_size / block_align
    };
    Some((sample_rate?, frames))
}

fn decode_sound_for_render(bytes: &[u8], extension: &str) -> Result<ez_audio::AudioClip, String> {
    match ez_audio::decode_audio(bytes, Some(extension)) {
        Ok(clip) => Ok(clip),
        Err(error) => {
            let decoded =
                rw_native_audio::decode_audio(bytes, Some(extension)).map_err(|fallback| {
                    format!("{error}; also failed as a Scratch sound: {fallback}")
                })?;
            let channels = usize::from(decoded.channels.max(1)).min(2);
            let frames = decoded.samples.len() / channels;
            let mut planar = vec![Vec::with_capacity(frames); channels];
            for frame in decoded.samples.chunks_exact(channels).take(frames) {
                for (target, sample) in planar.iter_mut().zip(frame.iter()) {
                    target.push(*sample);
                }
            }
            ez_audio::AudioClip::new(decoded.sample_rate, planar)
                .map_err(|clip_error| clip_error.to_string())
        }
    }
}

/// 編集済みの音は16bitステレオWAVにする。モノラルの入力は左右同じ音でステレオへそろえる。
fn render_edited_sound(
    bytes: &[u8],
    extension: &str,
    edits: &ez_core::EditList,
) -> Result<RenderedSound, String> {
    let source = decode_sound_for_render(bytes, extension)?;
    let rendered = ez_audio::render(&source, edits).map_err(|error| error.to_string())?;
    let stereo = if rendered.channel_count() == 1 {
        let channel = rendered.channel(0).unwrap_or(&[]).to_vec();
        ez_audio::AudioClip::new(rendered.sample_rate(), vec![channel.clone(), channel])
            .map_err(|error| error.to_string())?
    } else {
        rendered
    };
    let frames = stereo.frame_count();
    let sample_rate = stereo.sample_rate();
    let wav = ez_audio::encode_wav16(&stereo, None).map_err(|error| error.to_string())?;
    Ok(RenderedSound {
        wav,
        sample_rate,
        frames,
    })
}

fn costume_json(
    name: &str,
    asset_id: &str,
    format: &str,
    center: [f64; 2],
    resolution: f64,
) -> Value {
    json!({
        "name": name,
        "bitmapResolution": resolution,
        "dataFormat": format,
        "assetId": asset_id,
        "md5ext": format!("{asset_id}.{format}"),
        "rotationCenterX": center[0],
        "rotationCenterY": center[1],
    })
}

/// `.1z` から `.sb3` を作る。
pub fn build(file: &EzFile, options: &BuildOptions) -> Result<BuildOutput, Vec<BuildError>> {
    let program = Gen::new(file).run(options)?;

    let project = &file.project;
    let mut errors: Vec<BuildError> = Vec::new();
    let mut warnings = program.warnings.clone();

    // コスチュームを決める。
    let generated = generated_costumes(&program.needs);
    let generated_names: HashSet<&str> = generated.iter().map(|c| c.name.as_str()).collect();
    let lyric_names: HashSet<String> = project
        .timeline
        .lyrics
        .iter()
        .map(|l| l.costume.clone())
        .collect();
    let mut kept_costumes: Vec<&ez_core::Costume> = Vec::new();
    for costume in &project.costumes {
        let keep = program.costume_unknown
            || program.costume_exact.contains(&costume.name)
            || lyric_names.contains(&costume.name)
            || program
                .costume_prefixes
                .iter()
                .any(|p| costume.name.starts_with(p.as_str()));
        if keep {
            kept_costumes.push(costume);
        }
    }
    if program.costume_unknown {
        warnings.push("Costume names are built at runtime, so all costumes were kept".to_owned());
    }
    for name in &program.costume_exact {
        if !name.is_empty()
            && !project.costumes.iter().any(|c| c.name == *name)
            && !generated_names.contains(name.as_str())
        {
            let message = format!("Costume not found: {name}");
            if !warnings.contains(&message) {
                warnings.push(message);
            }
        }
    }

    // 音を決める。曲だけを残す。
    let mut kept_sounds: Vec<&ez_core::Sound> = Vec::new();
    if let Some(m_idx) = project.timeline.music
        && let Some(sound) = project.sounds.get(m_idx)
    {
        kept_sounds.push(sound);
    }

    // 素材を取りそろえる。
    let mut entries: Vec<AssetEntry> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut sprite_costumes: Vec<Value> = Vec::new();
    let mut used_files: HashSet<String> = HashSet::new();

    let blank = blank_svg();
    let blank_id = format!("{:x}", md5::compute(&blank));
    sprite_costumes.push(costume_json(
        BLANK_COSTUME_NAME,
        &blank_id,
        "svg",
        [0.0, 0.0],
        1.0,
    ));
    let blank_file_name = format!("{blank_id}.svg");
    if seen_files.insert(blank_file_name.clone()) {
        entries.push(AssetEntry {
            file_name: blank_file_name,
            bytes: blank.clone(),
            stored: false,
        });
    }
    let mut hsva_mismatches: Vec<&str> = Vec::new();
    for costume in &kept_costumes {
        let Some(format) = data_format(&costume.file) else {
            errors.push(BuildError::new(format!(
                "Unsupported costume format: {}",
                costume.file
            )));
            continue;
        };
        let Some(bytes) = file.assets.get(&costume.file) else {
            errors.push(BuildError::new(format!("Missing asset: {}", costume.file)));
            continue;
        };
        used_files.insert(costume.file.clone());
        let mut asset_bytes = bytes.to_vec();
        let mut center = costume.center;
        if format == "svg"
            && let Some((fixed, shift)) = expand_viewbox(bytes)
        {
            asset_bytes = fixed;
            center[0] += shift[0];
            center[1] += shift[1];
        }
        if program.hsva_costumes.contains(&costume.name) {
            // 普通の Queue でも使う絵は、色を変えると見た目が変わる。
            if format == "svg" && !program.queue_costumes.contains(&costume.name) {
                if let Some(red) = tint::tint_red(&asset_bytes) {
                    asset_bytes = red;
                }
            } else if format != "svg" || !tint::is_red(&asset_bytes) {
                hsva_mismatches.push(costume.name.as_str());
            }
        }
        let id = format!("{:x}", md5::compute(&asset_bytes));
        let resolution = bitmap_resolution(&asset_bytes, format, costume.size);
        sprite_costumes.push(costume_json(&costume.name, &id, format, center, resolution));
        let file_name = format!("{id}.{format}");
        if seen_files.insert(file_name.clone()) {
            entries.push(AssetEntry {
                file_name,
                bytes: asset_bytes,
                stored: format != "svg",
            });
        }
    }
    if let Some(first) = hsva_mismatches.first() {
        warnings.push(format!(
            "HSVA Queue needs red costumes in Scratch. The colors of {} (e.g. \"{first}\") may differ from the editor",
            if hsva_mismatches.len() == 1 {
                "1 costume".to_owned()
            } else {
                format!("{} costumes", hsva_mismatches.len())
            }
        ));
    }
    for generated_costume in &generated {
        let id = format!("{:x}", md5::compute(&generated_costume.bytes));
        sprite_costumes.push(costume_json(
            &generated_costume.name,
            &id,
            "svg",
            generated_costume.center,
            1.0,
        ));
        let file_name = format!("{id}.svg");
        if seen_files.insert(file_name.clone()) {
            entries.push(AssetEntry {
                file_name,
                bytes: generated_costume.bytes.clone(),
                stored: false,
            });
        }
    }
    let mut sprite_sounds: Vec<Value> = Vec::new();
    for sound in &kept_sounds {
        let Some(bytes) = file.assets.get(&sound.file) else {
            errors.push(BuildError::new(format!("Missing asset: {}", sound.file)));
            continue;
        };
        used_files.insert(sound.file.clone());
        let mut format = sound_format(&sound.file);
        let mut asset_bytes = bytes.to_vec();
        let mut rate = 44_100;
        let mut sample_count = 0;
        if !sound.edits.is_empty() {
            let extension = sound.file.rsplit('.').next().unwrap_or("");
            match render_edited_sound(bytes, extension, &sound.edits) {
                Ok(rendered) => {
                    rate = rendered.sample_rate;
                    sample_count = rendered.frames;
                    asset_bytes = rendered.wav;
                    format = "wav".to_owned();
                }
                Err(message) => {
                    errors.push(BuildError::new(format!(
                        "Could not apply the edits to sound \"{}\": {message}",
                        sound.name
                    )));
                    continue;
                }
            }
        } else if format == "wav"
            && let Some((wav_rate, wav_sample_count)) = wav_rate_and_count(&asset_bytes)
        {
            rate = wav_rate;
            sample_count = wav_sample_count;
        }
        if asset_bytes.len() > 10_000_000 {
            warnings.push(format!(
                "Sound \"{}\" is over 10 MB ({}). Scratch may not accept it",
                sound.name,
                size_text(asset_bytes.len())
            ));
        }
        let id = format!("{:x}", md5::compute(&asset_bytes));
        sprite_sounds.push(json!({
            "name": sound.name,
            "assetId": id,
            "dataFormat": format,
            "format": "",
            "rate": rate,
            "sampleCount": sample_count,
            "md5ext": format!("{id}.{format}"),
        }));
        let file_name = format!("{id}.{format}");
        if seen_files.insert(file_name.clone()) {
            entries.push(AssetEntry {
                file_name,
                bytes: asset_bytes,
                stored: format == "mp3",
            });
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }

    // 消した素材を数える。
    let mut removed_files: BTreeSet<String> = BTreeSet::new();
    for costume in &project.costumes {
        if !kept_costumes
            .iter()
            .any(|c| c.name == costume.name && c.file == costume.file)
            && !used_files.contains(&costume.file)
        {
            removed_files.insert(costume.file.clone());
        }
    }
    for sound in &project.sounds {
        if !kept_sounds
            .iter()
            .any(|s| s.name == sound.name && s.file == sound.file)
            && !used_files.contains(&sound.file)
        {
            removed_files.insert(sound.file.clone());
        }
    }
    for name in file.assets.keys() {
        if !used_files.contains(name)
            && !project.costumes.iter().any(|c| &c.file == name)
            && !project.sounds.iter().any(|s| &s.file == name)
        {
            removed_files.insert(name.clone());
        }
    }
    let removed_asset_bytes: usize = removed_files
        .iter()
        .filter_map(|name| file.assets.get(name).map(|b| b.len()))
        .sum();
    let removed_asset_count = removed_files.len();

    // project.json を作る。
    let lowerer = Lowerer::new(program.defs.clone(), block_id_prefix(project, &entries));
    let blocks = lowerer.lower_program(&program.flag_body);
    let block_count = blocks.len();

    let mut variables = Map::new();
    for (id, name) in &program.scalars {
        variables.insert(id.clone(), json!([name, 0]));
    }
    let author_costume_names: Vec<Value> = kept_costumes
        .iter()
        .map(|costume| json!(costume.name.as_str()))
        .collect();
    let mut lists = Map::new();
    for (id, name) in &program.lists {
        let initial = if program
            .costume_names_list
            .as_ref()
            .is_some_and(|(list_id, _)| list_id == id)
        {
            json!(author_costume_names.clone())
        } else if let Some(values) = program.list_contents.get(id) {
            json!(values)
        } else {
            json!([])
        };
        lists.insert(id.clone(), json!([name, initial]));
    }

    let sprite_name = match &options.sprite_name {
        Some(name) if !name.is_empty() && name != "Stage" => name.clone(),
        _ => {
            if project.name.is_empty() || project.name == "Stage" {
                "sprite".to_owned()
            } else {
                project.name.clone()
            }
        }
    };

    let stage_costumes = vec![costume_json("", &blank_id, "svg", [0.0, 0.0], 1.0)];
    let framerate = if project.stage.fps.fract() == 0.0 {
        format!("{}", project.stage.fps as i64)
    } else {
        format!("{}", project.stage.fps)
    };
    let comment_text = format!("{{\"framerate\":{framerate},\"hq\":true}} // _twconfig_");
    let stage_comments = json!({
        "0": {
            "blockId": null,
            "x": 10,
            "y": -10,
            "width": 448,
            "height": 100,
            "minimized": false,
            "text": comment_text,
        }
    });

    let sprite_target = json!({
        "isStage": false,
        "name": sprite_name,
        "variables": variables,
        "lists": lists,
        "blocks": blocks,
        "comments": {},
        "currentCostume": 0,
        "costumes": sprite_costumes,
        "sounds": sprite_sounds,
        "volume": 100,
        "layerOrder": 1,
        "visible": false,
        "x": 0,
        "y": 0,
        "size": 100,
        "direction": 90,
        "draggable": false,
        "rotationStyle": "all around",
    });
    let stage_target = json!({
        "isStage": true,
        "name": "Stage",
        "variables": {},
        "lists": {},
        "blocks": {},
        "comments": stage_comments,
        "broadcasts": {},
        "currentCostume": 0,
        "costumes": stage_costumes,
        "sounds": [],
        "volume": 100,
        "layerOrder": 0,
        "tempo": 60,
        "videoTransparency": 50,
        "videoState": "on",
        "textToSpeechLanguage": null,
    });
    let project_json = json!({
        "targets": [stage_target, sprite_target],
        "monitors": [],
        "extensions": ["pen"],
        "meta": {
            "semver": "3.0.0",
            "vm": "0.2.0",
            "agent": "ez-build",
        },
    });
    let project_json_text = serde_json::to_string(&project_json).map_err(|e| {
        vec![BuildError::new(format!(
            "Could not create project.json: {e}"
        ))]
    })?;
    if project_json_text.len() > 2_500_000 {
        warnings.push(format!(
            "project.json exceeds the 2.5MB decompression limit ({}). Largest functions: {}. Largest builtin blocks: {}",
            size_text(project_json_text.len()),
            top_counts_text(&program.function_block_counts),
            top_counts_text(&program.builtin_block_counts)
        ));
    }
    if project_json_text.len() > 5_000_000 {
        warnings.push(format!(
            "project.json exceeds Scratch's 5MB limit ({})",
            size_text(project_json_text.len())
        ));
    }
    let before = project
        .to_json()
        .map(|s| s.len())
        .unwrap_or(project_json_text.len());

    // ZIP にまとめる。
    let mut zip_entries: Vec<(String, Vec<u8>, bool)> = Vec::new();
    for entry in entries {
        zip_entries.push((entry.file_name, entry.bytes, entry.stored));
    }
    // Stage の背景も入れる。
    let stage_file = format!("{blank_id}.svg");
    if !zip_entries.iter().any(|(n, _, _)| n == &stage_file) {
        zip_entries.push((stage_file, blank.clone(), false));
    }
    zip_entries.push((
        "project.json".to_owned(),
        project_json_text.as_bytes().to_vec(),
        false,
    ));
    zip_entries.sort_by(|a, b| a.0.cmp(&b.0));

    let output_assets: Vec<&(String, Vec<u8>, bool)> = zip_entries
        .iter()
        .filter(|entry| entry.0 != "project.json")
        .collect();
    let asset_count = output_assets.len();
    let asset_bytes: usize = output_assets.iter().map(|entry| entry.1.len()).sum();
    for entry in output_assets {
        if entry.1.len() > 10_000_000 {
            warnings.push(format!(
                "Asset {} exceeds Scratch's 10MB limit ({})",
                entry.0,
                size_text(entry.1.len())
            ));
        }
    }

    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let fixed_time = DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).unwrap_or_default();
    for (name, bytes, stored) in &zip_entries {
        let method = if *stored {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let zip_options = SimpleFileOptions::default()
            .compression_method(method)
            .last_modified_time(fixed_time);
        writer.start_file(name, zip_options).map_err(|e| {
            vec![BuildError::new(format!(
                "Could not write the ZIP file: {e}"
            ))]
        })?;
        writer.write_all(bytes).map_err(|e| {
            vec![BuildError::new(format!(
                "Could not write the ZIP file: {e}"
            ))]
        })?;
    }
    let cursor = writer.finish().map_err(|e| {
        vec![BuildError::new(format!(
            "Could not write the ZIP file: {e}"
        ))]
    })?;
    let sb3 = cursor.into_inner();
    let compressed_size = sb3.len();

    Ok(BuildOutput {
        sb3,
        report: BuildReport {
            block_count,
            variable_count: program.scalars.len(),
            list_count: program.lists.len(),
            project_json_before: before,
            project_json_after: project_json_text.len(),
            asset_count,
            asset_bytes,
            compressed_size,
            removed_asset_count,
            removed_asset_bytes,
            warnings,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ez_core::{
        Assign, BinaryOp, Block, BlockId, Builtin, Costume, Expr, MathOp, Output, Place, Project,
        Sound, Stage, Stmt, Timeline,
    };
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn sample_project(frame: Vec<Block>) -> Project {
        Project {
            format: ez_core::FORMAT,
            name: "テスト".to_owned(),
            stage: Stage {
                width: 480,
                height: 360,
                fps: 30.0,
            },
            timeline: Timeline {
                bpm: 120.0,
                offset: 0.0,
                end: 1.0,
                music: None,
                sync: Vec::new(),
                sections: Vec::new(),
                lyrics: Vec::new(),
            },
            vars: vec![
                ez_core::Var {
                    name: "a".to_owned(),
                    kind: ez_core::VarKind::Scalar,
                },
                ez_core::Var {
                    name: "b".to_owned(),
                    kind: ez_core::VarKind::Array { len: 3 },
                },
            ],
            functions: Vec::new(),
            init: Vec::new(),
            frame,
            costumes: vec![Costume {
                group: None,
                name: "Red".to_owned(),
                file: "red.svg".to_owned(),
                center: [50.0, 50.0],
                size: [100.0, 100.0],
            }],
            sounds: vec![Sound {
                name: "music".to_owned(),
                file: "music.mp3".to_owned(),
                edits: ez_core::EditList::new(),
            }],
        }
    }

    fn sample_file(frame: Vec<Block>) -> EzFile {
        let mut assets: BTreeMap<String, Arc<[u8]>> = BTreeMap::new();
        assets.insert(
            "red.svg".to_owned(),
            Arc::from(
                b"<svg width=\"100\" height=\"100\" xmlns=\"http://www.w3.org/2000/svg\"></svg>"
                    .to_vec()
                    .into_boxed_slice(),
            ),
        );
        assets.insert(
            "music.mp3".to_owned(),
            Arc::from(vec![1u8, 2, 3].into_boxed_slice()),
        );
        EzFile {
            project: sample_project(frame),
            assets,
        }
    }

    fn block(id: u32, stmt: Stmt) -> Block {
        Block {
            id: BlockId(id),
            stmt,
        }
    }

    fn unzip_project(sb3: &[u8]) -> String {
        let mut archive = zip::ZipArchive::new(Cursor::new(sb3)).unwrap();
        let mut text = String::new();
        use std::io::Read as _;
        archive
            .by_name("project.json")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    }

    fn unzip_file(sb3: &[u8], name: &str) -> Vec<u8> {
        let mut archive = zip::ZipArchive::new(Cursor::new(sb3)).unwrap();
        let mut bytes = Vec::new();
        use std::io::Read as _;
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    }

    fn costume_names(project_json: &str) -> Vec<String> {
        let json: Value = serde_json::from_str(project_json).unwrap();
        json["targets"][1]["costumes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    }

    fn num(value: f64) -> Option<Expr> {
        Some(Expr::Num { value })
    }

    fn text(value: &str) -> Option<Expr> {
        Some(Expr::Text {
            value: value.to_owned(),
        })
    }

    fn flag(value: bool) -> Option<Expr> {
        Some(Expr::Bool { value })
    }

    fn shockwave_block(id: u32, shape: &str, x: f64, size: f64, grid: f64, stroke: f64) -> Block {
        block(
            id,
            Stmt::Builtin {
                builtin: Builtin::Shockwave,
                args: vec![
                    text(shape),
                    num(0.0),
                    num(1.0),
                    num(x),
                    num(0.0),
                    num(90.0),
                    num(size),
                    num(grid),
                    num(0.0),
                    num(100.0),
                    num(100.0),
                    num(0.0),
                    flag(true),
                    num(stroke),
                    num(0.0),
                    num(100.0),
                    num(100.0),
                    num(0.0),
                    flag(false),
                ],
                outputs: Vec::new(),
            },
        )
    }

    fn ima_adpcm_wav() -> Vec<u8> {
        let sample_rate = 22_050u32;
        let nibbles = [0x00, 0x12, 0x34, 0x88];
        let block_size = 4 + nibbles.len();
        let samples_per_block = (1 + nibbles.len() * 2) as u16;
        let data_bytes = block_size as u32;
        let fmt_size = 20u32;
        let riff_size = 4 + (8 + fmt_size) + (8 + data_bytes);
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&fmt_size.to_le_bytes());
        out.extend_from_slice(&0x0011u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&(sample_rate / 2).to_le_bytes());
        out.extend_from_slice(&(block_size as u16).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&samples_per_block.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        out.extend_from_slice(&16384i16.to_le_bytes());
        out.push(10);
        out.push(0);
        out.extend_from_slice(&nibbles);
        out
    }

    #[test]
    fn ima_adpcm_wav_decodes_and_reports_real_length() {
        let wav = ima_adpcm_wav();
        let clip = decode_sound_for_render(&wav, "wav").unwrap();
        assert_eq!(clip.sample_rate(), 22_050);
        assert_eq!(clip.frame_count(), 9);
        assert_eq!(wav_rate_and_count(&wav), Some((22_050, 9)));
    }

    fn small_wav() -> Vec<u8> {
        let left = vec![0.0, 0.25, -0.25, 0.5, -0.5, 0.0];
        let right = vec![0.0, -0.25, 0.25, -0.5, 0.5, 0.0];
        let clip = ez_audio::AudioClip::new(44_100, vec![left, right]).unwrap();
        ez_audio::encode_wav16(&clip, None).unwrap()
    }

    #[test]
    fn unedited_sound_is_written_byte_for_byte() {
        let mut file = sample_file(Vec::new());
        file.project.timeline.music = Some(0);
        let output = build(&file, &BuildOptions::default()).unwrap();
        let project_text = unzip_project(&output.sb3);
        let project: Value = serde_json::from_str(&project_text).unwrap();
        let md5ext = project["targets"][1]["sounds"][0]["md5ext"]
            .as_str()
            .unwrap();
        assert!(md5ext.ends_with(".mp3"));
        assert_eq!(unzip_file(&output.sb3, md5ext), vec![1, 2, 3]);
    }

    #[test]
    fn oversized_sound_is_warned() {
        let mut file = sample_file(Vec::new());
        file.project.timeline.music = Some(0);
        file.project.sounds[0].file = "big.wav".to_owned();
        file.assets.insert(
            "big.wav".to_owned(),
            std::sync::Arc::from(vec![0u8; 10_000_001].into_boxed_slice()),
        );
        let output = build(&file, &BuildOptions::default()).unwrap();
        assert!(
            output
                .report
                .warnings
                .iter()
                .any(|warning| warning.contains("over 10 MB"))
        );
    }

    #[test]
    fn unedited_wav_keeps_bytes_and_writes_real_length() {
        let mut file = sample_file(Vec::new());
        file.project.timeline.music = Some(0);
        file.project.sounds[0].file = "music.wav".to_owned();
        file.assets.remove("music.mp3");
        file.assets.insert(
            "music.wav".to_owned(),
            Arc::from(small_wav().into_boxed_slice()),
        );
        let output = build(&file, &BuildOptions::default()).unwrap();
        let project: Value = serde_json::from_str(&unzip_project(&output.sb3)).unwrap();
        let sound = &project["targets"][1]["sounds"][0];
        assert_eq!(sound["sampleCount"], 6);
        assert_eq!(sound["rate"], 44_100);
    }

    #[test]
    fn edited_sound_is_stereo_wav() {
        let mut file = sample_file(Vec::new());
        file.project.timeline.music = Some(0);
        file.project.sounds[0].file = "music.wav".to_owned();
        file.project.sounds[0]
            .edits
            .push(ez_core::EditOp::Trim { start: 1, end: 5 });
        file.assets.remove("music.mp3");
        file.assets.insert(
            "music.wav".to_owned(),
            Arc::from(small_wav().into_boxed_slice()),
        );
        let output = build(&file, &BuildOptions::default()).unwrap();
        let project_text = unzip_project(&output.sb3);
        let project: Value = serde_json::from_str(&project_text).unwrap();
        let sound = &project["targets"][1]["sounds"][0];
        assert_eq!(sound["dataFormat"], "wav");
        assert_eq!(sound["sampleCount"], 4);
        assert_eq!(sound["rate"], 44_100);
        let md5ext = sound["md5ext"].as_str().unwrap();
        assert!(md5ext.ends_with(".wav"));
        let wav = unzip_file(&output.sb3, md5ext);
        let clip = ez_audio::decode_audio(&wav, Some("wav")).unwrap();
        assert_eq!(clip.channel_count(), 2);
        assert_eq!(clip.frame_count(), 4);
    }

    #[test]
    fn playback_uses_project_timer() {
        let mut file = sample_file(Vec::new());
        file.project.timeline.music = Some(0);
        let output = build(&file, &BuildOptions::default()).unwrap();
        let project_text = unzip_project(&output.sb3);
        let project: Value = serde_json::from_str(&project_text).unwrap();
        let blocks = project["targets"][1]["blocks"].as_object().unwrap();
        let mut opcodes = Vec::new();
        let mut at = blocks.iter().find_map(|(id, block)| {
            (block["opcode"] == "event_whenflagclicked").then_some(id.as_str())
        });
        while let Some(id) = at {
            let block = &blocks[id];
            opcodes.push(block["opcode"].as_str().unwrap().to_owned());
            at = block["next"].as_str();
        }
        let reset = opcodes
            .iter()
            .position(|opcode| opcode == "sensing_resettimer")
            .expect("タイマーを戻すブロックがありません");
        assert_eq!(
            opcodes.get(reset + 1).map(String::as_str),
            Some("sound_play")
        );
        assert!(project_text.contains("sensing_timer"));
        assert!(!project_text.contains("control_wait"));
        assert!(!project_text.contains("~frame"));
    }

    /// 変数を横の位置に使う Render Queue。読まれない変数は書き出しで消えるので、読む側を作る。
    fn queue_at(id: u32, place: Place) -> Block {
        let mut args: Vec<Option<Expr>> = vec![None; 7];
        args[0] = Some(Expr::Read { place });
        args[1] = Some(Expr::Num { value: 10.0 });
        args[4] = Some(Expr::Text {
            value: "Red".to_owned(),
        });
        block(
            id,
            Stmt::Builtin {
                builtin: Builtin::Queue,
                args,
                outputs: Vec::new(),
            },
        )
    }

    #[test]
    fn flag_body_has_no_repeat_before_reset_timer() {
        use crate::ir::SStmt;

        fn has_repeat(stmts: &[SStmt]) -> bool {
            stmts.iter().any(|stmt| match stmt {
                SStmt::Repeat { .. } => true,
                SStmt::If { then, els, .. } => has_repeat(then) || has_repeat(els),
                SStmt::RepeatUntil { body, .. } => has_repeat(body),
                _ => false,
            })
        }

        let frame = vec![
            block(
                1,
                Stmt::Assign {
                    to: Place {
                        var: "a".to_owned(),
                        index: None,
                    },
                    how: Assign::Set,
                    value: Expr::Read {
                        place: Place {
                            var: "l".to_owned(),
                            index: Some(Box::new(Expr::Num { value: 1.0 })),
                        },
                    },
                },
            ),
            block(
                2,
                Stmt::Push {
                    list: "l".to_owned(),
                    value: Expr::Num { value: 1.0 },
                },
            ),
            block(
                4,
                Stmt::Assign {
                    to: Place {
                        var: "l".to_owned(),
                        index: Some(Box::new(Expr::Num { value: 1.0 })),
                    },
                    how: Assign::Set,
                    value: Expr::Num { value: 2.0 },
                },
            ),
            queue_at(
                3,
                Place {
                    var: "a".to_owned(),
                    index: None,
                },
            ),
        ];
        let mut file = sample_file(frame);
        file.project.vars.push(ez_core::Var {
            name: "l".to_owned(),
            kind: ez_core::VarKind::List,
        });
        let program = Gen::new(&file).run(&BuildOptions::default()).unwrap();
        let reset = program
            .flag_body
            .iter()
            .position(|stmt| matches!(stmt, SStmt::ResetTimer))
            .expect("タイマーを戻す命令がありません");
        assert!(
            !has_repeat(&program.flag_body[..reset]),
            "ResetTimer の前に繰り返しがあり、開始が1フレーム遅れます"
        );
        assert!(
            has_repeat(&program.defs[0].body),
            "控え取りの繰り返しが init の定義にありません"
        );
    }

    #[test]
    fn queue_and_easing_power_two() {
        let frame = vec![
            block(
                1,
                Stmt::Builtin {
                    builtin: Builtin::Easing,
                    args: vec![
                        Some(Expr::Text {
                            value: "In".to_owned(),
                        }),
                        Some(Expr::Num { value: 0.0 }),
                        Some(Expr::Num { value: 1.0 }),
                        Some(Expr::Num { value: 0.0 }),
                        Some(Expr::Num { value: 100.0 }),
                        None,
                        Some(Expr::Num { value: 2.0 }),
                        None,
                    ],
                    outputs: vec![Output {
                        to: Place {
                            var: "a".to_owned(),
                            index: None,
                        },
                        how: Assign::Set,
                    }],
                },
            ),
            block(
                2,
                Stmt::Builtin {
                    builtin: Builtin::Queue,
                    args: vec![
                        Some(Expr::Read {
                            place: Place {
                                var: "a".to_owned(),
                                index: None,
                            },
                        }),
                        Some(Expr::Num { value: 10.0 }),
                        None,
                        None,
                        Some(Expr::Text {
                            value: "Red".to_owned(),
                        }),
                        None,
                        None,
                    ],
                    outputs: Vec::new(),
                },
            ),
        ];
        let output = build(&sample_file(frame), &BuildOptions::default()).unwrap();
        let json = unzip_project(&output.sb3);
        assert!(json.contains("\"pen\""), "pen 拡張機能がない");
        let parsed: Value = serde_json::from_str(&json).unwrap();
        let config = parsed["targets"][0]["comments"]["0"]["text"]
            .as_str()
            .unwrap_or("");
        assert!(
            !config.contains("\"fencing\":false"),
            "出力側の座標フェンスが切られている: {config}"
        );
        assert!(json.contains("pen_stamp"), "スタンプがない");
        assert!(!json.contains("\"exp\""), "累乗が掛け算になっていない");
        assert!(output.report.block_count > 0);
        assert_eq!(output.report.compressed_size, output.sb3.len());
        assert!(output.report.asset_count > 0);
        assert!(output.report.summary_line().contains("compressed"));
        // 曲は指定されていないので、音は残らない。
        assert_eq!(output.report.removed_asset_count, 1);
    }

    #[test]
    fn constant_array_becomes_scalars() {
        let place = || Place {
            var: "b".to_owned(),
            index: Some(Box::new(Expr::Num { value: 2.0 })),
        };
        let frame = vec![
            block(
                1,
                Stmt::Assign {
                    to: place(),
                    how: Assign::Set,
                    value: Expr::Num { value: 57.0 },
                },
            ),
            queue_at(2, place()),
        ];
        let output = build(&sample_file(frame), &BuildOptions::default()).unwrap();
        let json = unzip_project(&output.sb3);
        assert!(!json.contains("data_itemoflist"), "配列がリストのまま");
        assert!(json.contains("\"57\""), "代入した値が使われていない");
        assert_eq!(output.report.list_count, 0);
    }

    #[test]
    fn unknown_function_is_error() {
        let inflated = Expr::Binary {
            kind: BinaryOp::Add,
            a: Box::new(Expr::Math {
                kind: MathOp::Sqrt,
                a: Box::new(Expr::Num { value: 4.0 }),
            }),
            b: Box::new(Expr::Num { value: 1.0 }),
        };
        let _ = inflated;
        let frame = vec![block(
            1,
            Stmt::Call {
                function: "ない関数".to_owned(),
                args: Vec::new(),
                outputs: Vec::new(),
            },
        )];
        let result = build(&sample_file(frame), &BuildOptions::default());
        let Err(errors) = result else {
            panic!("未定義の関数呼び出しがエラーになっていません");
        };
        assert!(
            errors.iter().any(|error| error.message.contains("Block 1")
                && error.message.contains("Function not found")),
            "原因のブロックがエラーに出ていません: {errors:?}"
        );
    }

    #[test]
    fn shockwave_sequence_is_shared_and_does_not_use_shape_costumes() {
        let frame = vec![
            shockwave_block(1, "Circle", 0.0, 100.0, 5.0, 0.0),
            shockwave_block(2, "Circle", 40.0, 80.0, 5.0, 0.0),
        ];
        let output = build(&sample_file(frame), &BuildOptions::default()).unwrap();
        let json = unzip_project(&output.sb3);
        let names = costume_names(&json);
        let shock: Vec<&String> = names
            .iter()
            .filter(|name| name.starts_with("Shock//Circle_g5_f15_s0_o"))
            .collect();
        assert_eq!(shock.len(), 15, "連番が共有されていない: {names:?}");
        assert!(
            !names.iter().any(|name| name.starts_with("Shapes//")),
            "連番にしない絵が残っている: {names:?}"
        );
        let md5s: std::collections::HashSet<String> = {
            let project: Value = serde_json::from_str(&json).unwrap();
            project["targets"][1]["costumes"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| {
                    c["name"]
                        .as_str()
                        .is_some_and(|name| name.starts_with("Shock//"))
                })
                .map(|c| c["md5ext"].as_str().unwrap().to_owned())
                .collect()
        };
        assert!(
            md5s.len() < shock.len(),
            "見分けがつかないコマが共有されていない"
        );
    }

    #[test]
    fn shockwave_omitted_length_is_1_2_seconds_in_sb3() {
        let mut shock = shockwave_block(1, "Circle", 0.0, 100.0, 0.0, 0.0);
        let Stmt::Builtin { args, .. } = &mut shock.stmt else {
            unreachable!();
        };
        args[Builtin::Shockwave.param_index("length").unwrap()] = None;
        let output = build(&sample_file(vec![shock]), &BuildOptions::default()).unwrap();
        let json = unzip_project(&output.sb3);
        assert!(json.contains("2.4"), "120bpmなら長さは2.4拍: {json}");
        let names = costume_names(&json);
        assert!(
            names
                .iter()
                .any(|name| name.starts_with("Shock//Circle_g0_f36_")),
            "1.2秒分の連番がない: {names:?}"
        );
    }

    #[test]
    fn shockwave_stroke_makes_body_sequence() {
        let frame = vec![shockwave_block(1, "Rect", 0.0, 100.0, 5.0, 5.0)];
        let output = build(&sample_file(frame), &BuildOptions::default()).unwrap();
        let names = costume_names(&unzip_project(&output.sb3));
        let outer = names
            .iter()
            .filter(|name| name.starts_with("Shock//Rect_g5_f15_s0.05_o"))
            .count();
        let body = names
            .iter()
            .filter(|name| name.starts_with("Shock//Rect_g5_f15_s0.05_b"))
            .count();
        assert_eq!((outer, body), (15, 15), "{names:?}");
    }

    #[test]
    fn modulo_costume_names_keep_only_that_range() {
        let frame = vec![
            block(
                1,
                Stmt::Assign {
                    to: Place {
                        var: "a".to_owned(),
                        index: None,
                    },
                    how: Assign::Add,
                    value: Expr::Num { value: 1.0 },
                },
            ),
            block(
                2,
                Stmt::Builtin {
                    builtin: Builtin::Queue,
                    args: vec![
                        num(0.0),
                        num(0.0),
                        num(0.0),
                        num(100.0),
                        Some(Expr::Binary {
                            kind: BinaryOp::Join,
                            a: Box::new(Expr::Text {
                                value: "c".to_owned(),
                            }),
                            b: Box::new(Expr::Binary {
                                kind: BinaryOp::Mod,
                                a: Box::new(Expr::Read {
                                    place: Place {
                                        var: "a".to_owned(),
                                        index: None,
                                    },
                                }),
                                b: Box::new(Expr::Num { value: 3.0 }),
                            }),
                        }),
                        flag(false),
                        flag(false),
                    ],
                    outputs: Vec::new(),
                },
            ),
        ];
        let mut file = sample_file(frame);
        file.project.init = vec![block(
            3,
            Stmt::Assign {
                to: Place {
                    var: "a".to_owned(),
                    index: None,
                },
                how: Assign::Set,
                value: Expr::Num { value: 0.0 },
            },
        )];
        file.project.costumes = (0..5)
            .map(|n| Costume {
                group: None,
                name: format!("c{n}"),
                file: format!("c{n}.svg"),
                center: [50.0, 50.0],
                size: [100.0, 100.0],
            })
            .collect();
        file.assets = file
            .project
            .costumes
            .iter()
            .map(|costume| {
                (
                    costume.file.clone(),
                    Arc::from(
                        b"<svg width=\"100\" height=\"100\" xmlns=\"http://www.w3.org/2000/svg\"></svg>"
                            .to_vec()
                            .into_boxed_slice(),
                    ),
                )
            })
            .collect();
        let output = build(&file, &BuildOptions::default()).unwrap();
        let names = costume_names(&unzip_project(&output.sb3));
        for wanted in ["c0", "c1", "c2"] {
            assert!(names.iter().any(|name| name == wanted), "{names:?}");
        }
        for removed in ["c3", "c4"] {
            assert!(!names.iter().any(|name| name == removed), "{names:?}");
        }
    }

    #[test]
    fn only_used_shape_levels_are_written() {
        let make = |builtin, args| {
            block(
                1,
                Stmt::Builtin {
                    builtin,
                    args,
                    outputs: Vec::new(),
                },
            )
        };
        let mut line = make(
            Builtin::Line,
            vec![
                num(0.0),
                num(0.0),
                num(100.0),
                num(0.0),
                num(10.0),
                num(0.0),
                num(100.0),
                num(100.0),
                num(0.0),
                flag(false),
                flag(false),
                flag(false),
            ],
        );
        let mut arc = make(
            Builtin::Arc,
            vec![
                num(0.0),
                num(0.0),
                num(0.0),
                num(60.0),
                num(0.0),
                num(100.0),
                num(0.0),
                num(100.0),
                num(100.0),
                num(0.0),
                flag(false),
            ],
        );
        let mut shape = make(
            Builtin::Shape,
            vec![
                text("Rect"),
                num(0.0),
                num(0.0),
                num(50.0),
                num(100.0),
                num(90.0),
                num(0.0),
                num(100.0),
                num(100.0),
                num(0.0),
                flag(false),
            ],
        );
        line.id = BlockId(1);
        arc.id = BlockId(2);
        shape.id = BlockId(3);
        let output = build(
            &sample_file(vec![line, arc, shape]),
            &BuildOptions::default(),
        )
        .unwrap();
        let names = costume_names(&unzip_project(&output.sb3));
        assert!(names.iter().any(|name| name == "Shapes//Line3"));
        assert!(!names.iter().any(|name| name == "Shapes//Line1"));
        assert!(names.iter().any(|name| name == "Shapes//ArcA3"));
        assert!(!names.iter().any(|name| name.starts_with("Shapes//ArcB")));
        assert!(names.iter().any(|name| name == "Shapes//Rect9"));
        assert_eq!(
            names
                .iter()
                .filter(|name| name.starts_with("Shapes//Rect"))
                .count(),
            1,
            "{names:?}"
        );
    }

    #[test]
    fn invalid_shape_writes_no_shape_costumes() {
        let shape = block(
            1,
            Stmt::Builtin {
                builtin: Builtin::Shape,
                args: vec![
                    text("Missing"),
                    num(0.0),
                    num(0.0),
                    num(0.0),
                    num(100.0),
                    num(90.0),
                    num(0.0),
                    num(100.0),
                    num(100.0),
                    num(0.0),
                    flag(false),
                ],
                outputs: Vec::new(),
            },
        );
        let output = build(&sample_file(vec![shape]), &BuildOptions::default()).unwrap();
        let names = costume_names(&unzip_project(&output.sb3));
        assert!(
            !names.iter().any(|name| name.starts_with("Shapes//")),
            "使わない形が残っている: {names:?}"
        );
    }

    #[test]
    fn dynamic_shockwave_grid_is_build_error() {
        let mut shock = shockwave_block(1, "Circle", 0.0, 100.0, 5.0, 0.0);
        if let Stmt::Builtin { args, .. } = &mut shock.stmt {
            args[7] = Some(Expr::Read {
                place: Place {
                    var: "grid".to_owned(),
                    index: None,
                },
            });
        }
        let result = build(&sample_file(vec![shock]), &BuildOptions::default());
        let errors = result.expect_err("格子が読めないのにビルドできました");
        assert!(
            errors.iter().any(|error| error.message.contains("Block 1")),
            "{errors:?}"
        );
    }

    #[test]
    fn dynamic_shape_keeps_all_shape_levels() {
        let shape = block(
            1,
            Stmt::Builtin {
                builtin: Builtin::Shape,
                args: vec![
                    Some(Expr::Read {
                        place: Place {
                            var: "a".to_owned(),
                            index: None,
                        },
                    }),
                    num(0.0),
                    num(0.0),
                    num(0.0),
                    num(100.0),
                    num(90.0),
                    num(0.0),
                    num(100.0),
                    num(100.0),
                    num(0.0),
                    flag(false),
                ],
                outputs: Vec::new(),
            },
        );
        let mut file = sample_file(vec![shape]);
        file.project.init = vec![block(
            2,
            Stmt::Assign {
                to: Place {
                    var: "a".to_owned(),
                    index: None,
                },
                how: Assign::Set,
                value: Expr::Text {
                    value: "Rect".to_owned(),
                },
            },
        )];
        let output = build(&file, &BuildOptions::default()).unwrap();
        let names = costume_names(&unzip_project(&output.sb3));
        for kind in ["Rect", "Hex", "StarA", "StarB", "Arrow"] {
            assert!(
                names
                    .iter()
                    .any(|name| name == &format!("Shapes//{kind}13")),
                "{kind} の最細段がない: {names:?}"
            );
        }
    }

    #[test]
    fn author_svg_viewbox_expansion_keeps_centered_position() {
        let mut file = sample_file(vec![block(
            1,
            Stmt::Builtin {
                builtin: Builtin::Queue,
                args: vec![num(0.0), num(0.0), None, None, text("Red"), None, None],
                outputs: Vec::new(),
            },
        )]);
        file.assets.insert(
            "red.svg".to_owned(),
            Arc::from(
                br##"<svg width="100" height="100" viewBox="0 0 100 100" xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="100" height="100" fill="none" stroke="#f00" stroke-width="20"/></svg>"##
                    .to_vec()
                    .into_boxed_slice(),
            ),
        );
        let output = build(&file, &BuildOptions::default()).unwrap();
        let json = unzip_project(&output.sb3);
        let project: Value = serde_json::from_str(&json).unwrap();
        let costume = project["targets"][1]["costumes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "Red")
            .unwrap();
        assert_eq!(costume["rotationCenterX"], 60.0);
        assert_eq!(costume["rotationCenterY"], 60.0);
        let asset_name = costume["md5ext"].as_str().unwrap();
        let svg = String::from_utf8(unzip_file(&output.sb3, asset_name)).unwrap();
        assert!(svg.contains("width=\"120\""), "{svg}");
        assert!(svg.contains("viewBox=\"-10 -10 120 120\""), "{svg}");
    }

    #[test]
    fn block_ids_differ_between_projects() {
        let ids = |value: f64| {
            let file = sample_file(vec![block(
                1,
                Stmt::Assign {
                    to: Place {
                        var: "a".to_owned(),
                        index: None,
                    },
                    how: Assign::Set,
                    value: Expr::Num { value },
                },
            )]);
            let output = build(&file, &BuildOptions::default()).unwrap();
            let json: Value = serde_json::from_str(&unzip_project(&output.sb3)).unwrap();
            let blocks = json["targets"][1]["blocks"].as_object().unwrap();
            blocks.keys().cloned().collect::<BTreeSet<_>>()
        };
        assert!(ids(1.0).is_disjoint(&ids(2.0)));
        assert_eq!(ids(1.0), ids(1.0));
    }
}
