//! 変換結果。時計とコスチューム名の引き方もここにある。

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::fmt::Write;
use std::hash::Hasher;

use ez_core::{Costume, Project, Timeline};

use crate::analyze::Sem;
use crate::emit;
use crate::error::Diagnostic;
use crate::op::Compiled;
use crate::value::finite_i64;

/// `Project` を実行できる形にしたもの。
pub struct Program {
    pub(crate) code: Compiled,
    pub(crate) init_key: u128,
    pub(crate) init_reuse_key: u128,
    pub(crate) layout_key: u128,
    pub(crate) num_init: Vec<f64>,
    pub(crate) val_text: Vec<bool>,
    pub(crate) list_count: u32,
    pub(crate) names: Vec<NameLoc>,
    pub(crate) costumes: CostumeIndex,
    pub(crate) clock: ClockData,
    pub(crate) camera: CameraSlots,
}

pub(crate) struct NameLoc {
    pub name: String,
    pub kind: NameKind,
}

#[derive(Clone, Copy)]
pub(crate) enum NameKind {
    Num(u32),
    Nums { base: u32, len: u32 },
    Val(u32),
    Vals { base: u32, len: u32 },
    List(u32),
}

#[derive(Clone, Copy)]
pub(crate) struct CameraSlots {
    pub x: u32,
    pub y: u32,
    pub zoom: u32,
    pub direction: u32,
    pub sx: u32,
    pub sy: u32,
    pub szoom: u32,
    pub sdir: u32,
    pub hue: u32,
}

pub(crate) struct CostumeIndex {
    pub by_name: HashMap<String, u32>,
    pub prefixes: HashMap<String, Vec<(i64, u32)>>,
}

pub(crate) struct ClockData {
    pub bpm: f64,
    pub offset: f64,
    pub sections: Vec<SectionClock>,
    pub lyrics: Vec<(f64, f64)>,
}

pub(crate) struct SectionClock {
    pub start: f64,
    pub end: f64,
    pub fps: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ClockNow {
    pub beat: f64,
    pub seconds: f64,
    pub section: f64,
    pub lyric: f64,
}

pub(crate) struct HashWriter<'a> {
    first: &'a mut DefaultHasher,
    second: &'a mut DefaultHasher,
}

impl Write for HashWriter<'_> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.first.write(text.as_bytes());
        self.second.write(text.as_bytes());
        Ok(())
    }
}

pub(crate) fn hash128(write: impl FnOnce(&mut HashWriter)) -> u128 {
    let mut first = DefaultHasher::new();
    let mut second = DefaultHasher::new();
    second.write_u8(0xa5);
    {
        let mut writer = HashWriter {
            first: &mut first,
            second: &mut second,
        };
        write(&mut writer);
    }
    ((first.finish() as u128) << 64) | u128::from(second.finish())
}

/// `frame` 以外の、init の結果に入りうる入力。
///
/// 同じプロセス内でだけ比べる。再利用できるか外れたときは実行し直すので、判定は常に安全側に倒れる。
pub(crate) fn init_key(project: &Project) -> u128 {
    hash128(|writer| {
        write!(
            writer,
            "{:?}\0{:?}\0{:?}\0{:?}\0{:?}\0{:?}\0{:?}\0{:?}",
            project.format,
            project.name,
            project.stage,
            project.timeline,
            project.vars,
            project.functions,
            project.init,
            project.costumes,
        )
        .expect("hash write");
        write!(writer, "\0{:?}", project.sounds).expect("hash write");
    })
}

/// init の結果を置く変数スロットの並び。frame だけを変えたときは変わらない。
pub(crate) fn layout_key(sem: &Sem) -> u128 {
    hash128(|writer| {
        write!(
            writer,
            "{:?}\0{:?}\0{:?}\0{:?}\0{:?}",
            sem.globals, sem.func_locals, sem.num_init, sem.val_text, sem.list_count,
        )
        .expect("hash write");
    })
}

impl Program {
    /// 前のプログラムの `init` 直後の状態を、このプログラムへ引き継げるか。
    pub fn same_init(&self, other: &Self) -> bool {
        self.layout_key == other.layout_key
            && (self.init_key == other.init_key || self.init_reuse_key == other.init_reuse_key)
    }

    #[cfg(feature = "wasm")]
    pub(crate) fn compile_wasm_code(&self, project: &Project) -> Option<Compiled> {
        let sem = crate::analyze::analyze(project);
        if !sem.diags.is_empty() || layout_key(&sem) != self.layout_key {
            return None;
        }
        if init_key(project) != self.init_key {
            return None;
        }
        let n_start = (usize::from(self.code.const_count) + self.code.num_reg_slots.len())
            .min(usize::from(u16::MAX)) as u16;
        let v_start = (usize::from(self.code.text_count) + self.code.val_reg_slots.len())
            .min(usize::from(u16::MAX)) as u16;
        crate::emit::emit_basic(project, &sem, n_start, v_start)
    }

    pub fn compile(project: &Project) -> Result<Self, Vec<Diagnostic>> {
        Self::compile_inner(project, u16::MAX)
    }

    #[cfg(feature = "oracle")]
    #[doc(hidden)]
    pub fn compile_with_fixed_num_limit(
        project: &Project,
        fixed_num_limit: u16,
    ) -> Result<Self, Vec<Diagnostic>> {
        Self::compile_inner(project, fixed_num_limit)
    }

    fn compile_inner(project: &Project, fixed_num_limit: u16) -> Result<Self, Vec<Diagnostic>> {
        let sem = crate::analyze::analyze(project);
        if !sem.diags.is_empty() {
            return Err(sem.diags);
        }
        emit::emit(project, sem, fixed_num_limit)
    }
}

impl ClockData {
    pub(crate) fn from_timeline(timeline: &Timeline) -> Self {
        let mut data = Self {
            bpm: timeline.bpm,
            offset: timeline.offset,
            sections: timeline
                .sections
                .iter()
                .map(|section| SectionClock {
                    start: section.start,
                    end: section.end,
                    fps: section.fps,
                })
                .collect(),
            lyrics: timeline
                .lyrics
                .iter()
                .enumerate()
                .map(|(index, lyric)| (lyric.beat, (index + 1) as f64))
                .collect(),
        };
        data.lyrics.sort_by(|a, b| a.0.total_cmp(&b.0));
        data
    }

    pub(crate) fn at(&self, seconds: f64) -> ClockNow {
        let raw_beat = self.seconds_to_beat(seconds);
        let section_at = self
            .sections
            .iter()
            .position(|section| section.start <= raw_beat && raw_beat < section.end);
        let (q_seconds, beat) = match section_at.and_then(|index| self.sections[index].fps) {
            Some(fps) if fps.is_finite() && fps > 0.0 => {
                let q = (seconds * fps).floor() / fps;
                (q, self.seconds_to_beat(q))
            }
            _ => (seconds, raw_beat),
        };
        ClockNow {
            beat,
            seconds: q_seconds,
            section: section_at.map(|index| (index + 1) as f64).unwrap_or(0.0),
            lyric: lyric_index(&self.lyrics, beat),
        }
    }

    fn seconds_to_beat(&self, seconds: f64) -> f64 {
        (seconds - self.offset) * self.bpm / 60.0
    }
}

fn lyric_index(lyrics: &[(f64, f64)], beat: f64) -> f64 {
    let at = lyrics.partition_point(|(start, _)| *start <= beat);
    if at == 0 { 0.0 } else { lyrics[at - 1].1 }
}

pub(crate) fn costume_index(costumes: &[Costume]) -> CostumeIndex {
    let mut by_name = HashMap::new();
    let mut prefixes: HashMap<String, Vec<(i64, u32)>> = HashMap::new();
    for (index, costume) in costumes.iter().enumerate() {
        let index = index as u32;
        if by_name.contains_key(&costume.name) {
            continue;
        }
        if let Some((prefix, number)) = split_numeric_suffix(&costume.name) {
            prefixes
                .entry(prefix.to_string())
                .or_default()
                .push((number, index));
        }
        by_name.insert(costume.name.clone(), index);
    }
    for entries in prefixes.values_mut() {
        entries.sort_by_key(|entry| entry.0);
        entries.dedup_by_key(|entry| entry.0);
    }
    CostumeIndex { by_name, prefixes }
}

fn split_numeric_suffix(name: &str) -> Option<(&str, i64)> {
    let bytes = name.as_bytes();
    let mut index = bytes.len();
    while index > 0 && bytes[index - 1].is_ascii_digit() {
        index -= 1;
    }
    if index == bytes.len() {
        return None;
    }
    let (prefix, suffix) = name.split_at(index);
    let number = suffix.parse::<i64>().ok()?;
    if suffix != number.to_string() {
        return None;
    }
    Some((prefix, number))
}

pub(crate) fn lookup_prefix(index: &CostumeIndex, prefix: &str, number: f64) -> Option<u32> {
    let number = finite_i64(number)?;
    let entries = index.prefixes.get(prefix)?;
    let at = entries
        .binary_search_by_key(&number, |entry| entry.0)
        .ok()?;
    Some(entries[at].1)
}

pub(crate) fn names_from(sem: &Sem) -> Vec<NameLoc> {
    sem.globals
        .iter()
        .map(|global| NameLoc {
            name: global.name.clone(),
            kind: match global.slot {
                crate::analyze::Slot::Num(slot) => NameKind::Num(slot),
                crate::analyze::Slot::Nums { base, len } => NameKind::Nums { base, len },
                crate::analyze::Slot::Val(slot) => NameKind::Val(slot),
                crate::analyze::Slot::Vals { base, len } => NameKind::Vals { base, len },
                crate::analyze::Slot::List(slot) => NameKind::List(slot),
                crate::analyze::Slot::Empty => NameKind::Num(0),
            },
        })
        .collect()
}

impl Program {
    pub(crate) fn from_parts(sem: &Sem, code: Compiled, camera: CameraSlots) -> Self {
        Self {
            code,
            init_key: 0,
            init_reuse_key: 0,
            layout_key: 0,
            num_init: sem.num_init.clone(),
            val_text: sem.val_text.clone(),
            list_count: sem.list_count,
            names: names_from(sem),
            costumes: CostumeIndex {
                by_name: HashMap::new(),
                prefixes: HashMap::new(),
            },
            clock: ClockData {
                bpm: 0.0,
                offset: 0.0,
                sections: Vec::new(),
                lyrics: Vec::new(),
            },
            camera,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_fps_uses_raw_beat_and_quantized_clock() {
        let clock = ClockData {
            bpm: 60.0,
            offset: 0.0,
            sections: vec![
                SectionClock {
                    start: 0.0,
                    end: 1.0,
                    fps: Some(1.0),
                },
                SectionClock {
                    start: 1.0,
                    end: 10.0,
                    fps: None,
                },
            ],
            lyrics: vec![(0.5, 1.0), (1.0, 2.0), (2.0, 3.0)],
        };
        let early = clock.at(0.9);
        assert_eq!(early.section, 1.0);
        assert_eq!(early.seconds, 0.0);
        assert_eq!(early.beat, 0.0);
        assert_eq!(early.lyric, 0.0);
        let later = clock.at(1.5);
        assert_eq!(later.section, 2.0);
        assert_eq!(later.beat, 1.5);
        assert_eq!(later.lyric, 2.0);
        let at_two = clock.at(2.0);
        assert_eq!(at_two.lyric, 3.0);
    }
}
