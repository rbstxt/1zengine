//! アプリ全体のキー割り当て。入力欄に focus があるときは動かさない。

use egui::{Context, Event, Key, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShortcutAction {
    TogglePlay,
    Undo,
    Redo,
    Save,
    SaveAs,
    Open,
    Home,
    StepFrameBackward,
    StepFrameForward,
    StepBeatBackward,
    StepBeatForward,
}

#[derive(Clone, Debug, Default)]
pub struct ShortcutActions {
    pub toggle_play: bool,
    pub undo: bool,
    pub redo: bool,
    pub save: bool,
    pub save_as: bool,
    pub open: bool,
    pub home: bool,
    /// 右方向を正とするフレーム数。
    pub frame_steps: i32,
    /// 右方向を正とする拍数。
    pub beat_steps: i32,
}

impl ShortcutActions {
    fn push(&mut self, action: ShortcutAction) {
        match action {
            ShortcutAction::TogglePlay => self.toggle_play = true,
            ShortcutAction::Undo => self.undo = true,
            ShortcutAction::Redo => self.redo = true,
            ShortcutAction::Save => self.save = true,
            ShortcutAction::SaveAs => self.save_as = true,
            ShortcutAction::Open => self.open = true,
            ShortcutAction::Home => self.home = true,
            ShortcutAction::StepFrameBackward => self.frame_steps -= 1,
            ShortcutAction::StepFrameForward => self.frame_steps += 1,
            ShortcutAction::StepBeatBackward => self.beat_steps -= 1,
            ShortcutAction::StepBeatForward => self.beat_steps += 1,
        }
    }
}

fn pressed(modifiers: Modifiers, pattern: Modifiers) -> bool {
    modifiers.matches_exact(pattern)
}

fn action_for_key(key: Key, modifiers: Modifiers) -> Option<ShortcutAction> {
    let command = Modifiers::COMMAND;
    let shift_command = command | Modifiers::SHIFT;
    if key == Key::Z && pressed(modifiers, shift_command) {
        return Some(ShortcutAction::Redo);
    }
    if key == Key::Y && pressed(modifiers, Modifiers::CTRL) {
        return Some(ShortcutAction::Redo);
    }
    if key == Key::Z && pressed(modifiers, command) {
        return Some(ShortcutAction::Undo);
    }
    if key == Key::S && pressed(modifiers, shift_command) {
        return Some(ShortcutAction::SaveAs);
    }
    if key == Key::S && pressed(modifiers, command) {
        return Some(ShortcutAction::Save);
    }
    if key == Key::O && pressed(modifiers, command) {
        return Some(ShortcutAction::Open);
    }
    match key {
        Key::Space if pressed(modifiers, Modifiers::NONE) => Some(ShortcutAction::TogglePlay),
        Key::Home if pressed(modifiers, Modifiers::NONE) => Some(ShortcutAction::Home),
        Key::ArrowLeft if pressed(modifiers, Modifiers::SHIFT) => {
            Some(ShortcutAction::StepBeatBackward)
        }
        Key::ArrowRight if pressed(modifiers, Modifiers::SHIFT) => {
            Some(ShortcutAction::StepBeatForward)
        }
        Key::ArrowLeft if pressed(modifiers, Modifiers::NONE) => {
            Some(ShortcutAction::StepFrameBackward)
        }
        Key::ArrowRight if pressed(modifiers, Modifiers::NONE) => {
            Some(ShortcutAction::StepFrameForward)
        }
        _ => None,
    }
}

fn canvas_action(action: ShortcutAction) -> bool {
    matches!(
        action,
        ShortcutAction::TogglePlay
            | ShortcutAction::StepFrameBackward
            | ShortcutAction::StepFrameForward
            | ShortcutAction::StepBeatBackward
            | ShortcutAction::StepBeatForward
    )
}

fn action_if_enabled(
    key: Key,
    modifiers: Modifiers,
    text_input_active: bool,
    preserve_editor_keys: bool,
    preserve_sound_keys: bool,
) -> Option<ShortcutAction> {
    if text_input_active {
        return None;
    }
    let action = action_for_key(key, modifiers)?;
    if (preserve_editor_keys && canvas_action(action))
        || (preserve_sound_keys
            && matches!(
                action,
                ShortcutAction::TogglePlay | ShortcutAction::Undo | ShortcutAction::Redo
            ))
    {
        None
    } else {
        Some(action)
    }
}

/// このフレームのショートカットを取り出し、ほかの欄へ渡さないように消費する。
/// `preserve_editor_keys` の間は、キャンバスが使う矢印とSpaceを残す。
/// `preserve_sound_keys` の間はSpaceとundo/redoを残し、音エディターへ渡す。
pub fn consume(
    ctx: &Context,
    preserve_editor_keys: bool,
    preserve_sound_keys: bool,
) -> ShortcutActions {
    let text_input_active = ctx.text_edit_focused();
    ctx.input_mut(|input| {
        let mut actions = ShortcutActions::default();
        input.events.retain(|event| {
            let action = match event {
                Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } => action_if_enabled(
                    *key,
                    *modifiers,
                    text_input_active,
                    preserve_editor_keys,
                    preserve_sound_keys,
                ),
                _ => None,
            };
            if let Some(action) = action {
                actions.push(action);
                false
            } else {
                true
            }
        });
        actions
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_assignments() {
        let command = Modifiers::COMMAND;
        assert_eq!(action_for_key(Key::Z, command), Some(ShortcutAction::Undo));
        assert_eq!(
            action_for_key(Key::Z, command | Modifiers::SHIFT),
            Some(ShortcutAction::Redo)
        );
        assert_eq!(
            action_for_key(Key::Y, Modifiers::CTRL),
            Some(ShortcutAction::Redo)
        );
        assert_eq!(action_for_key(Key::S, command), Some(ShortcutAction::Save));
        assert_eq!(
            action_for_key(Key::Space, Modifiers::NONE),
            Some(ShortcutAction::TogglePlay)
        );
        assert_eq!(
            action_for_key(Key::Home, Modifiers::NONE),
            Some(ShortcutAction::Home)
        );
        assert_eq!(
            action_for_key(Key::ArrowLeft, Modifiers::NONE),
            Some(ShortcutAction::StepFrameBackward)
        );
        assert_eq!(
            action_for_key(Key::ArrowRight, Modifiers::SHIFT),
            Some(ShortcutAction::StepBeatForward)
        );
    }

    #[test]
    fn text_input_disables_shortcuts() {
        for (key, modifiers) in [
            (Key::Space, Modifiers::NONE),
            (Key::Z, Modifiers::COMMAND),
            (Key::S, Modifiers::COMMAND),
            (Key::ArrowLeft, Modifiers::NONE),
        ] {
            assert_eq!(action_if_enabled(key, modifiers, true, false, false), None);
            assert!(action_if_enabled(key, modifiers, false, false, false).is_some());
        }
    }

    #[test]
    fn costume_editor_keeps_canvas_keys_but_not_undo() {
        for (key, modifiers) in [
            (Key::Space, Modifiers::NONE),
            (Key::ArrowLeft, Modifiers::NONE),
            (Key::ArrowRight, Modifiers::NONE),
            (Key::ArrowLeft, Modifiers::SHIFT),
            (Key::ArrowRight, Modifiers::SHIFT),
        ] {
            assert_eq!(action_if_enabled(key, modifiers, false, true, false), None);
            assert!(action_if_enabled(key, modifiers, false, false, false).is_some());
        }
        assert_eq!(
            action_if_enabled(Key::Z, Modifiers::COMMAND, false, true, false),
            Some(ShortcutAction::Undo)
        );
        assert_eq!(
            action_if_enabled(
                Key::Z,
                Modifiers::COMMAND | Modifiers::SHIFT,
                false,
                true,
                false
            ),
            Some(ShortcutAction::Redo)
        );
    }

    #[test]
    fn sound_editor_keeps_space_and_undo() {
        assert_eq!(
            action_if_enabled(Key::Space, Modifiers::NONE, false, false, true),
            None
        );
        assert_eq!(
            action_if_enabled(Key::ArrowLeft, Modifiers::NONE, false, false, true),
            Some(ShortcutAction::StepFrameBackward)
        );
        assert_eq!(
            action_if_enabled(Key::Z, Modifiers::COMMAND, false, false, true),
            None
        );
    }
}
