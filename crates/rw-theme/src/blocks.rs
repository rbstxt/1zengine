//! scratch-blocks palettes and extension assets from TurboWarp's theme definitions.

use egui::Color32;
use egui::ecolor::{hsv_from_rgb, rgb_from_hsv};

use crate::theme::{hex, hexa};
use crate::{Accent, Mode, Theme};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlockTheme {
    #[default]
    Three,
    Dark,
    HighContrast,
    /// The addon supplies the custom palette at runtime.
    Custom,
}

/// The four colors used to draw a block, including its field background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockColors {
    pub primary: Color32,
    pub secondary: Color32,
    pub tertiary: Color32,
    pub quaternary: Color32,
}

#[derive(Clone, Copy, Debug)]
pub struct BlockPalette {
    pub motion: BlockColors,
    pub looks: BlockColors,
    pub sounds: BlockColors,
    pub control: BlockColors,
    pub event: BlockColors,
    pub sensing: BlockColors,
    pub pen: BlockColors,
    pub operators: BlockColors,
    pub data: BlockColors,
    pub data_lists: BlockColors,
    pub more: BlockColors,
    pub addons: BlockColors,
    pub text: Color32,
    pub workspace: Color32,
    pub toolbox_hover: Color32,
    pub toolbox_selected: Color32,
    pub toolbox_text: Color32,
    pub toolbox: Color32,
    pub black_text: Color32,
    pub flyout: Color32,
    pub scrollbar: Color32,
    pub scrollbar_hover: Color32,
    pub text_field: Color32,
    pub text_field_text: Color32,
    pub insertion_marker: Color32,
    pub insertion_marker_opacity: f32,
    pub drag_shadow_opacity: f32,
    pub stack_glow: Color32,
    pub stack_glow_size: f32,
    pub stack_glow_opacity: f32,
    pub replacement_glow: Color32,
    pub replacement_glow_size: f32,
    pub replacement_glow_opacity: f32,
    pub colour_picker_stroke: Color32,
    pub field_shadow: Color32,
    pub drop_down_shadow: Color32,
    pub num_pad_background: Color32,
    pub num_pad_border: Color32,
    pub num_pad_active_background: Color32,
    pub num_pad_text: Color32,
    pub value_report_background: Color32,
    pub value_report_border: Color32,
    pub value_report_foreground: Color32,
    pub menu_hover: Color32,
    pub context_menu_background: Color32,
    pub context_menu_border: Color32,
    pub context_menu_foreground: Color32,
    pub context_menu_active_background: Color32,
    pub context_menu_disabled_foreground: Color32,
    pub flyout_label_color: Color32,
    pub checkbox_inactive_background: Color32,
    pub checkbox_inactive_border: Color32,
    pub checkbox_active_background: Color32,
    pub checkbox_active_border: Color32,
    pub checkbox_check: Color32,
    pub button_border: Color32,
    pub button_active_background: Color32,
    pub button_foreground: Color32,
    pub zoom_icon_filter: &'static str,
    pub grid_color: Color32,
}

// scratch-gui lib/themes/blocks/three.js:1-125
const THREE: BlockPalette = BlockPalette {
    motion: BlockColors {
        primary: hex(0x4C97FF),    // scratch-gui lib/themes/blocks/three.js:3
        secondary: hex(0x4280D7),  // scratch-gui lib/themes/blocks/three.js:4
        tertiary: hex(0x3373CC),   // scratch-gui lib/themes/blocks/three.js:5
        quaternary: hex(0x3373CC), // scratch-gui lib/themes/blocks/three.js:6
    },
    looks: BlockColors {
        primary: hex(0x9966FF),    // scratch-gui lib/themes/blocks/three.js:9
        secondary: hex(0x855CD6),  // scratch-gui lib/themes/blocks/three.js:10
        tertiary: hex(0x774DCB),   // scratch-gui lib/themes/blocks/three.js:11
        quaternary: hex(0x774DCB), // scratch-gui lib/themes/blocks/three.js:12
    },
    sounds: BlockColors {
        primary: hex(0xCF63CF),    // scratch-gui lib/themes/blocks/three.js:15
        secondary: hex(0xC94FC9),  // scratch-gui lib/themes/blocks/three.js:16
        tertiary: hex(0xBD42BD),   // scratch-gui lib/themes/blocks/three.js:17
        quaternary: hex(0xBD42BD), // scratch-gui lib/themes/blocks/three.js:18
    },
    control: BlockColors {
        primary: hex(0xFFAB19),    // scratch-gui lib/themes/blocks/three.js:21
        secondary: hex(0xEC9C13),  // scratch-gui lib/themes/blocks/three.js:22
        tertiary: hex(0xCF8B17),   // scratch-gui lib/themes/blocks/three.js:23
        quaternary: hex(0xCF8B17), // scratch-gui lib/themes/blocks/three.js:24
    },
    event: BlockColors {
        primary: hex(0xFFBF00),    // scratch-gui lib/themes/blocks/three.js:27
        secondary: hex(0xE6AC00),  // scratch-gui lib/themes/blocks/three.js:28
        tertiary: hex(0xCC9900),   // scratch-gui lib/themes/blocks/three.js:29
        quaternary: hex(0xCC9900), // scratch-gui lib/themes/blocks/three.js:30
    },
    sensing: BlockColors {
        primary: hex(0x5CB1D6),    // scratch-gui lib/themes/blocks/three.js:33
        secondary: hex(0x47A8D1),  // scratch-gui lib/themes/blocks/three.js:34
        tertiary: hex(0x2E8EB8),   // scratch-gui lib/themes/blocks/three.js:35
        quaternary: hex(0x2E8EB8), // scratch-gui lib/themes/blocks/three.js:36
    },
    pen: BlockColors {
        primary: hex(0x0FBD8C),    // scratch-gui lib/themes/blocks/three.js:39
        secondary: hex(0x0DA57A),  // scratch-gui lib/themes/blocks/three.js:40
        tertiary: hex(0x0B8E69),   // scratch-gui lib/themes/blocks/three.js:41
        quaternary: hex(0x0B8E69), // scratch-gui lib/themes/blocks/three.js:42
    },
    operators: BlockColors {
        primary: hex(0x59C059),    // scratch-gui lib/themes/blocks/three.js:45
        secondary: hex(0x46B946),  // scratch-gui lib/themes/blocks/three.js:46
        tertiary: hex(0x389438),   // scratch-gui lib/themes/blocks/three.js:47
        quaternary: hex(0x389438), // scratch-gui lib/themes/blocks/three.js:48
    },
    data: BlockColors {
        primary: hex(0xFF8C1A),    // scratch-gui lib/themes/blocks/three.js:51
        secondary: hex(0xFF8000),  // scratch-gui lib/themes/blocks/three.js:52
        tertiary: hex(0xDB6E00),   // scratch-gui lib/themes/blocks/three.js:53
        quaternary: hex(0xDB6E00), // scratch-gui lib/themes/blocks/three.js:54
    },
    data_lists: BlockColors {
        primary: hex(0xFF661A),    // scratch-gui lib/themes/blocks/three.js:59
        secondary: hex(0xFF5500),  // scratch-gui lib/themes/blocks/three.js:60
        tertiary: hex(0xE64D00),   // scratch-gui lib/themes/blocks/three.js:61
        quaternary: hex(0xE64D00), // scratch-gui lib/themes/blocks/three.js:62
    },
    more: BlockColors {
        primary: hex(0xFF6680),    // scratch-gui lib/themes/blocks/three.js:65
        secondary: hex(0xFF4D6A),  // scratch-gui lib/themes/blocks/three.js:66
        tertiary: hex(0xFF3355),   // scratch-gui lib/themes/blocks/three.js:67
        quaternary: hex(0xFF3355), // scratch-gui lib/themes/blocks/three.js:68
    },
    addons: BlockColors {
        primary: hex(0x29BEB8),    // scratch-gui lib/themes/blocks/three.js:71
        secondary: hex(0x3AA8A4),  // scratch-gui lib/themes/blocks/three.js:72
        tertiary: hex(0x3AA8A4),   // scratch-gui lib/themes/blocks/three.js:73
        quaternary: hex(0x3AA8A4), // scratch-gui lib/themes/blocks/three.js:74
    },
    text: hex(0xFFFFFF),                        // scratch-gui lib/themes/blocks/three.js:76
    workspace: hex(0xF9F9F9),                   // scratch-gui lib/themes/blocks/three.js:77
    toolbox_hover: hex(0x4C97FF),               // scratch-gui lib/themes/blocks/three.js:78
    toolbox_selected: hex(0xE9EEF2),            // scratch-gui lib/themes/blocks/three.js:79
    toolbox_text: hex(0x575E75),                // scratch-gui lib/themes/blocks/three.js:80
    toolbox: hex(0xFFFFFF),                     // scratch-gui lib/themes/blocks/three.js:81
    black_text: hex(0x575E75),                  // scratch-gui lib/themes/blocks/three.js:82
    flyout: hex(0xF9F9F9),                      // scratch-gui lib/themes/blocks/three.js:83
    scrollbar: hex(0xCECDCE),                   // scratch-gui lib/themes/blocks/three.js:84
    scrollbar_hover: hex(0xCECDCE),             // scratch-gui lib/themes/blocks/three.js:85
    text_field: hex(0xFFFFFF),                  // scratch-gui lib/themes/blocks/three.js:86
    text_field_text: hex(0x575E75),             // scratch-gui lib/themes/blocks/three.js:87
    insertion_marker: hex(0x000000),            // scratch-gui lib/themes/blocks/three.js:88
    insertion_marker_opacity: 0.2,              // scratch-gui lib/themes/blocks/three.js:89
    drag_shadow_opacity: 0.6,                   // scratch-gui lib/themes/blocks/three.js:90
    stack_glow: hex(0xFFF200),                  // scratch-gui lib/themes/blocks/three.js:91
    stack_glow_size: 4.0,                       // scratch-gui lib/themes/blocks/three.js:92
    stack_glow_opacity: 1.0,                    // scratch-gui lib/themes/blocks/three.js:93
    replacement_glow: hex(0xFFFFFF),            // scratch-gui lib/themes/blocks/three.js:94
    replacement_glow_size: 2.0,                 // scratch-gui lib/themes/blocks/three.js:95
    replacement_glow_opacity: 1.0,              // scratch-gui lib/themes/blocks/three.js:96
    colour_picker_stroke: hex(0xFFFFFF),        // scratch-gui lib/themes/blocks/three.js:97
    field_shadow: hexa(0xFFFFFF4D),             // scratch-gui lib/themes/blocks/three.js:99 (rgba(255,255,255,0.3))
    drop_down_shadow: hexa(0x0000004D),         // scratch-gui lib/themes/blocks/three.js:100 (rgba(0,0,0,0.3))
    num_pad_background: hex(0x547AB2),          // scratch-gui lib/themes/blocks/three.js:101
    num_pad_border: hex(0x435F91),              // scratch-gui lib/themes/blocks/three.js:102
    num_pad_active_background: hex(0x435F91),   // scratch-gui lib/themes/blocks/three.js:103
    num_pad_text: Color32::WHITE,               // scratch-gui lib/themes/blocks/three.js:104
    value_report_background: hex(0xFFFFFF),     // scratch-gui lib/themes/blocks/three.js:105
    value_report_border: hex(0xAAAAAA),         // scratch-gui lib/themes/blocks/three.js:106
    value_report_foreground: hex(0x000000),     // scratch-gui lib/themes/blocks/three.js:107
    menu_hover: hexa(0x00000033),               // scratch-gui lib/themes/blocks/three.js:108 (rgba(0,0,0,0.2))
    context_menu_background: hex(0xFFFFFF),     // scratch-gui lib/themes/blocks/three.js:109
    context_menu_border: hex(0xCCCCCC),         // scratch-gui lib/themes/blocks/three.js:110
    context_menu_foreground: hex(0x000000),     // scratch-gui lib/themes/blocks/three.js:111
    context_menu_active_background: hex(0xD6E9F8), // scratch-gui lib/themes/blocks/three.js:112
    context_menu_disabled_foreground: hex(0xCCCCCC), // scratch-gui lib/themes/blocks/three.js:113
    flyout_label_color: hex(0x575E75),          // scratch-gui lib/themes/blocks/three.js:114
    checkbox_inactive_background: hex(0xFFFFFF), // scratch-gui lib/themes/blocks/three.js:115
    checkbox_inactive_border: hex(0xC8C8C8),    // scratch-gui lib/themes/blocks/three.js:116
    checkbox_active_background: hex(0x4C97FF),  // scratch-gui lib/themes/blocks/three.js:117
    checkbox_active_border: hex(0x3373CC),      // scratch-gui lib/themes/blocks/three.js:118
    checkbox_check: hex(0xFFFFFF),              // scratch-gui lib/themes/blocks/three.js:119
    button_border: hex(0xC6C6C6),               // scratch-gui lib/themes/blocks/three.js:120
    button_active_background: hex(0xFFFFFF),    // scratch-gui lib/themes/blocks/three.js:121
    button_foreground: hex(0x575E75),           // scratch-gui lib/themes/blocks/three.js:122
    zoom_icon_filter: "none",                   // scratch-gui lib/themes/blocks/three.js:123
    grid_color: hex(0xDDDDDD),                  // scratch-gui lib/themes/blocks/three.js:124
};

// scratch-gui lib/themes/blocks/dark.js:3-80
const DARK: BlockPalette = BlockPalette {
    motion: BlockColors {
        primary: hex(0x0F1E33),    // scratch-gui lib/themes/blocks/dark.js:5
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:6
        tertiary: hex(0x4C97FF),   // scratch-gui lib/themes/blocks/dark.js:7
        quaternary: hex(0x4C97FF), // scratch-gui lib/themes/blocks/dark.js:8
    },
    looks: BlockColors {
        primary: hex(0x1E1433),    // scratch-gui lib/themes/blocks/dark.js:11
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:12
        tertiary: hex(0x9966FF),   // scratch-gui lib/themes/blocks/dark.js:13
        quaternary: hex(0x9966FF), // scratch-gui lib/themes/blocks/dark.js:14
    },
    sounds: BlockColors {
        primary: hex(0x291329),    // scratch-gui lib/themes/blocks/dark.js:17
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:18
        tertiary: hex(0xCF63CF),   // scratch-gui lib/themes/blocks/dark.js:19
        quaternary: hex(0xCF63CF), // scratch-gui lib/themes/blocks/dark.js:20
    },
    control: BlockColors {
        primary: hex(0x332205),    // scratch-gui lib/themes/blocks/dark.js:23
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:24
        tertiary: hex(0xFFAB19),   // scratch-gui lib/themes/blocks/dark.js:25
        quaternary: hex(0xFFAB19), // scratch-gui lib/themes/blocks/dark.js:26
    },
    event: BlockColors {
        primary: hex(0x332600),    // scratch-gui lib/themes/blocks/dark.js:29
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:30
        tertiary: hex(0xFFBF00),   // scratch-gui lib/themes/blocks/dark.js:31
        quaternary: hex(0xFFBF00), // scratch-gui lib/themes/blocks/dark.js:32
    },
    sensing: BlockColors {
        primary: hex(0x12232A),    // scratch-gui lib/themes/blocks/dark.js:35
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:36
        tertiary: hex(0x5CB1D6),   // scratch-gui lib/themes/blocks/dark.js:37
        quaternary: hex(0x5CB1D6), // scratch-gui lib/themes/blocks/dark.js:38
    },
    pen: BlockColors {
        primary: hex(0x03251C),    // scratch-gui lib/themes/blocks/dark.js:41
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:42
        tertiary: hex(0x0FBD8C),   // scratch-gui lib/themes/blocks/dark.js:43
        quaternary: hex(0x0FBD8C), // scratch-gui lib/themes/blocks/dark.js:44
    },
    operators: BlockColors {
        primary: hex(0x112611),    // scratch-gui lib/themes/blocks/dark.js:47
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:48
        tertiary: hex(0x59C059),   // scratch-gui lib/themes/blocks/dark.js:49
        quaternary: hex(0x59C059), // scratch-gui lib/themes/blocks/dark.js:50
    },
    data: BlockColors {
        primary: hex(0x331C05),    // scratch-gui lib/themes/blocks/dark.js:53
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:54
        tertiary: hex(0xFF8C1A),   // scratch-gui lib/themes/blocks/dark.js:55
        quaternary: hex(0xFF8C1A), // scratch-gui lib/themes/blocks/dark.js:56
    },
    data_lists: BlockColors {
        primary: hex(0x331405),    // scratch-gui lib/themes/blocks/dark.js:59
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:60
        tertiary: hex(0xFF661A),   // scratch-gui lib/themes/blocks/dark.js:61
        quaternary: hex(0xFF661A), // scratch-gui lib/themes/blocks/dark.js:62
    },
    more: BlockColors {
        primary: hex(0x331419),    // scratch-gui lib/themes/blocks/dark.js:65
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:66
        tertiary: hex(0xFF6680),   // scratch-gui lib/themes/blocks/dark.js:67
        quaternary: hex(0xFF6680), // scratch-gui lib/themes/blocks/dark.js:68
    },
    addons: BlockColors {
        primary: hex(0x0B3331),    // scratch-gui lib/themes/blocks/dark.js:71
        secondary: hex(0x4C4C4C),  // scratch-gui lib/themes/blocks/dark.js:72
        tertiary: hex(0x34E4D0),   // scratch-gui lib/themes/blocks/dark.js:73
        quaternary: hex(0x34E4D0), // scratch-gui lib/themes/blocks/dark.js:74
    },
    text: hexa(0xFFFFFFB3),        // scratch-gui lib/themes/blocks/dark.js:76 (rgba(255,255,255,.7))
    text_field_text: hex(0xE5E5E5), // scratch-gui lib/themes/blocks/dark.js:77
    text_field: hex(0x4C4C4C),     // scratch-gui lib/themes/blocks/dark.js:78
    menu_hover: hexa(0xFFFFFF4D),  // scratch-gui lib/themes/blocks/dark.js:79 (rgba(255,255,255,0.3))
    ..THREE
};

// scratch-gui lib/themes/blocks/high-contrast.js:8-95
const HIGH_CONTRAST: BlockPalette = BlockPalette {
    motion: BlockColors {
        primary: hex(0x80B5FF),    // scratch-gui lib/themes/blocks/high-contrast.js:10
        secondary: hex(0xB3D2FF),  // scratch-gui lib/themes/blocks/high-contrast.js:11
        tertiary: hex(0x3373CC),   // scratch-gui lib/themes/blocks/high-contrast.js:12
        quaternary: hex(0xCCE1FF), // scratch-gui lib/themes/blocks/high-contrast.js:13
    },
    looks: BlockColors {
        primary: hex(0xCCB3FF),    // scratch-gui lib/themes/blocks/high-contrast.js:16
        secondary: hex(0xDDCCFF),  // scratch-gui lib/themes/blocks/high-contrast.js:17
        tertiary: hex(0x774DCB),   // scratch-gui lib/themes/blocks/high-contrast.js:18
        quaternary: hex(0xEEE5FF), // scratch-gui lib/themes/blocks/high-contrast.js:19
    },
    sounds: BlockColors {
        primary: hex(0xE19DE1),    // scratch-gui lib/themes/blocks/high-contrast.js:22
        secondary: hex(0xFFB3FF),  // scratch-gui lib/themes/blocks/high-contrast.js:23
        tertiary: hex(0xBD42BD),   // scratch-gui lib/themes/blocks/high-contrast.js:24
        quaternary: hex(0xFFCCFF), // scratch-gui lib/themes/blocks/high-contrast.js:25
    },
    control: BlockColors {
        primary: hex(0xFFBE4C),    // scratch-gui lib/themes/blocks/high-contrast.js:29
        secondary: hex(0xFFDA99),  // scratch-gui lib/themes/blocks/high-contrast.js:30
        tertiary: hex(0xCF8B17),   // scratch-gui lib/themes/blocks/high-contrast.js:31
        quaternary: hex(0xFFE3B3), // scratch-gui lib/themes/blocks/high-contrast.js:32
    },
    event: BlockColors {
        primary: hex(0xFFD966),    // scratch-gui lib/themes/blocks/high-contrast.js:35
        secondary: hex(0xFFECB3),  // scratch-gui lib/themes/blocks/high-contrast.js:36
        tertiary: hex(0xCC9900),   // scratch-gui lib/themes/blocks/high-contrast.js:37
        quaternary: hex(0xFFF2CC), // scratch-gui lib/themes/blocks/high-contrast.js:38
    },
    sensing: BlockColors {
        primary: hex(0x85C4E0),    // scratch-gui lib/themes/blocks/high-contrast.js:41
        secondary: hex(0xAED8EA),  // scratch-gui lib/themes/blocks/high-contrast.js:42
        tertiary: hex(0x2E8EB8),   // scratch-gui lib/themes/blocks/high-contrast.js:43
        quaternary: hex(0xC2E2F0), // scratch-gui lib/themes/blocks/high-contrast.js:44
    },
    pen: BlockColors {
        primary: hex(0x13ECAF),    // scratch-gui lib/themes/blocks/high-contrast.js:47
        secondary: hex(0x75F0CD),  // scratch-gui lib/themes/blocks/high-contrast.js:48
        tertiary: hex(0x0B8E69),   // scratch-gui lib/themes/blocks/high-contrast.js:49
        quaternary: hex(0xA3F5DE), // scratch-gui lib/themes/blocks/high-contrast.js:50
    },
    operators: BlockColors {
        primary: hex(0x7ECE7E),    // scratch-gui lib/themes/blocks/high-contrast.js:53
        secondary: hex(0xB5E3B5),  // scratch-gui lib/themes/blocks/high-contrast.js:54
        tertiary: hex(0x389438),   // scratch-gui lib/themes/blocks/high-contrast.js:55
        quaternary: hex(0xDAF1DA), // scratch-gui lib/themes/blocks/high-contrast.js:56
    },
    data: BlockColors {
        primary: hex(0xFFA54C),    // scratch-gui lib/themes/blocks/high-contrast.js:59
        secondary: hex(0xFFCC99),  // scratch-gui lib/themes/blocks/high-contrast.js:60
        tertiary: hex(0xDB6E00),   // scratch-gui lib/themes/blocks/high-contrast.js:61
        quaternary: hex(0xFFE5CC), // scratch-gui lib/themes/blocks/high-contrast.js:62
    },
    data_lists: BlockColors {
        primary: hex(0xFF9966),    // scratch-gui lib/themes/blocks/high-contrast.js:67
        secondary: hex(0xFFCAB0),  // scratch-gui lib/themes/blocks/high-contrast.js:68
        tertiary: hex(0xE64D00),   // scratch-gui lib/themes/blocks/high-contrast.js:69
        quaternary: hex(0xFFDDCC), // scratch-gui lib/themes/blocks/high-contrast.js:70
    },
    more: BlockColors {
        primary: hex(0xFF99AA),    // scratch-gui lib/themes/blocks/high-contrast.js:73
        secondary: hex(0xFFCCD5),  // scratch-gui lib/themes/blocks/high-contrast.js:74
        tertiary: hex(0xFF3355),   // scratch-gui lib/themes/blocks/high-contrast.js:75
        quaternary: hex(0xFFE5EA), // scratch-gui lib/themes/blocks/high-contrast.js:76
    },
    addons: BlockColors {
        primary: hex(0x34E4D0),    // scratch-gui lib/themes/blocks/high-contrast.js:79
        secondary: hex(0x71E2D5),  // scratch-gui lib/themes/blocks/high-contrast.js:80
        tertiary: hex(0x29B2A2),   // scratch-gui lib/themes/blocks/high-contrast.js:81
        quaternary: hex(0x9EE2DB), // scratch-gui lib/themes/blocks/high-contrast.js:82
    },
    text: hex(0x000000),            // scratch-gui lib/themes/blocks/high-contrast.js:84
    text_field_text: hex(0x000000), // scratch-gui lib/themes/blocks/high-contrast.js:85
    toolbox_text: hex(0x000000),    // scratch-gui lib/themes/blocks/high-contrast.js:86
    black_text: hex(0x000000),      // scratch-gui lib/themes/blocks/high-contrast.js:87
    toolbox_hover: hex(0x3373CC),   // scratch-gui lib/themes/blocks/high-contrast.js:89
    insertion_marker: hex(0x000000), // scratch-gui lib/themes/blocks/high-contrast.js:90
    insertion_marker_opacity: 0.2,  // scratch-gui lib/themes/blocks/high-contrast.js:91
    field_shadow: hexa(0xFFFFFF4D), // scratch-gui lib/themes/blocks/high-contrast.js:92 (rgba(255,255,255,0.3))
    drag_shadow_opacity: 0.6,       // scratch-gui lib/themes/blocks/high-contrast.js:93
    menu_hover: hexa(0xFFFFFF4D),   // scratch-gui lib/themes/blocks/high-contrast.js:94 (rgba(255,255,255,0.3))
    ..THREE
};

// scratch-gui lib/themes/gui/dark.js:49-73
const GUI_DARK: BlockPalette = BlockPalette {
    insertion_marker: hex(0xCCCCCC),              // scratch-gui lib/themes/gui/dark.js:50
    workspace: hex(0x1E1E1E),                     // scratch-gui lib/themes/gui/dark.js:51
    toolbox_selected: hex(0x1E1E1E),              // scratch-gui lib/themes/gui/dark.js:52
    toolbox_text: hex(0xCCCCCC),                  // scratch-gui lib/themes/gui/dark.js:53
    toolbox: hex(0x111111),                       // scratch-gui lib/themes/gui/dark.js:54
    flyout: hex(0x111111),                        // scratch-gui lib/themes/gui/dark.js:55
    scrollbar: hex(0x666666),                     // scratch-gui lib/themes/gui/dark.js:56
    value_report_background: hex(0x1E1E1E),       // scratch-gui lib/themes/gui/dark.js:57
    value_report_border: hex(0x333333),           // scratch-gui lib/themes/gui/dark.js:58
    value_report_foreground: hex(0xEEEEEE),       // scratch-gui lib/themes/gui/dark.js:59
    context_menu_background: hex(0x111111),       // scratch-gui lib/themes/gui/dark.js:60
    context_menu_border: hexa(0xFFFFFF26),        // scratch-gui lib/themes/gui/dark.js:61
    context_menu_foreground: hex(0xEEEEEE),       // scratch-gui lib/themes/gui/dark.js:62
    context_menu_active_background: hex(0x2E2E2E), // scratch-gui lib/themes/gui/dark.js:63
    context_menu_disabled_foreground: hex(0x666666), // scratch-gui lib/themes/gui/dark.js:64
    flyout_label_color: hex(0xCCCCCC),            // scratch-gui lib/themes/gui/dark.js:65
    checkbox_inactive_background: hex(0x222222),  // scratch-gui lib/themes/gui/dark.js:66
    checkbox_inactive_border: hex(0xC8C8C8),      // scratch-gui lib/themes/gui/dark.js:67
    button_border: hex(0xC6C6C6),                 // scratch-gui lib/themes/gui/dark.js:68
    button_active_background: hex(0x222222),      // scratch-gui lib/themes/gui/dark.js:69
    button_foreground: hex(0xCCCCCC),             // scratch-gui lib/themes/gui/dark.js:70
    zoom_icon_filter: "invert(100%)",             // scratch-gui lib/themes/gui/dark.js:71
    grid_color: hex(0x484848),                    // scratch-gui lib/themes/gui/dark.js:72
    ..THREE
};

// scratch-gui lib/themes/accent/red.js:19-22, rainbow.js:22-25
const RED: BlockPalette = BlockPalette {
    checkbox_active_background: hex(0xFF4C4C), // scratch-gui lib/themes/accent/red.js:20
    checkbox_active_border: hex(0xCC3333),     // scratch-gui lib/themes/accent/red.js:21
    ..THREE
};

impl Default for BlockPalette {
    fn default() -> Self {
        THREE
    }
}

impl BlockTheme {
    pub const fn media_folder(self) -> &'static str {
        match self {
            Self::HighContrast => "blocks-media/high-contrast",
            _ => "blocks-media/default",
        }
    }

    /// Resolve custom extension colors. The default extension uses the palette's `pen` instead.
    /// `None` means the extension or editor-theme addon controls its own colors.
    pub fn custom_extension_colors(self, primary: Color32) -> Option<BlockColors> {
        let [r, g, b, _] = primary.to_srgba_unmultiplied();
        let (hue, sat, val) = hsv_from_rgb([r, g, b].map(|channel| f32::from(channel) / 255.0));
        let color = |saturation, value| {
            let [r, g, b] =
                rgb_from_hsv((hue, saturation, value)).map(|channel| (channel * 255.0) as u8);
            Color32::from_rgb(r, g, b)
        };
        match self {
            // scratch-gui lib/themes/blocks/dark.js:84-95
            Self::Dark => Some(BlockColors {
                primary: color(sat, (val - 0.70).max(0.20)), // scratch-gui lib/themes/blocks/dark.js:87
                secondary: hex(0x4C4C4C),                    // scratch-gui lib/themes/blocks/dark.js:90
                tertiary: primary,                           // scratch-gui lib/themes/blocks/dark.js:91
                quaternary: primary,                         // scratch-gui lib/themes/blocks/dark.js:92
            }),
            // scratch-gui lib/themes/blocks/high-contrast.js:117-143
            Self::HighContrast => Some(BlockColors {
                primary: color((sat - 0.20).clamp(0.0, 0.50), (val + 0.20).clamp(0.80, 1.0)), // scratch-gui lib/themes/blocks/high-contrast.js:120-121
                secondary: color((sat - 0.40).clamp(0.0, 0.50), (val + 0.20).clamp(0.80, 1.0)), // scratch-gui lib/themes/blocks/high-contrast.js:126-127
                tertiary: color(sat, (val - 0.20).max(0.0)), // scratch-gui lib/themes/blocks/high-contrast.js:132
                quaternary: color((sat - 0.60).max(0.0), (val + 0.20).clamp(0.90, 1.0)), // scratch-gui lib/themes/blocks/high-contrast.js:137-138
            }),
            _ => None,
        }
    }

    /// Palette-aware block icon. Upstream uses the same image in the category menu.
    pub fn extension_icon(self, extension_id: &str) -> Option<&'static [u8]> {
        if self != Self::HighContrast {
            return None;
        }
        Some(match extension_id {
            "music" => include_bytes!("../assets/blocks/extensions/musicIcon.svg").as_slice(),
            "pen" => include_bytes!("../assets/blocks/extensions/penIcon.svg").as_slice(),
            "text2speech" => {
                include_bytes!("../assets/blocks/extensions/text2speechIcon.svg").as_slice()
            }
            "translate" => {
                include_bytes!("../assets/blocks/extensions/translateIcon.svg").as_slice()
            }
            "videoSensing" => {
                include_bytes!("../assets/blocks/extensions/videoSensingIcon.svg").as_slice()
            }
            _ => return None,
        })
    }

    /// High-contrast overrides, keyed by the path relative to `media_folder()`.
    pub fn media_override(self, path: &str) -> Option<&'static [u8]> {
        if self != Self::HighContrast {
            return None;
        }
        Some(match path {
            "comment-arrow-down.svg" => {
                include_bytes!("../assets/blocks/comment-arrow-down.svg").as_slice()
            }
            "comment-arrow-up.svg" => {
                include_bytes!("../assets/blocks/comment-arrow-up.svg").as_slice()
            }
            "delete-x.svg" => include_bytes!("../assets/blocks/delete-x.svg").as_slice(),
            "dropdown-arrow.svg" => {
                include_bytes!("../assets/blocks/dropdown-arrow.svg").as_slice()
            }
            "eyedropper.svg" => include_bytes!("../assets/blocks/eyedropper.svg").as_slice(),
            "icons/arrow_button.svg" => {
                include_bytes!("../assets/blocks/icons/arrow_button.svg").as_slice()
            }
            "repeat.svg" => include_bytes!("../assets/blocks/repeat.svg").as_slice(),
            "rotate-left.svg" => include_bytes!("../assets/blocks/rotate-left.svg").as_slice(),
            "rotate-right.svg" => include_bytes!("../assets/blocks/rotate-right.svg").as_slice(),
            "zoom-in.svg" => include_bytes!("../assets/blocks/zoom-in.svg").as_slice(),
            "zoom-out.svg" => include_bytes!("../assets/blocks/zoom-out.svg").as_slice(),
            "zoom-reset.svg" => include_bytes!("../assets/blocks/zoom-reset.svg").as_slice(),
            _ => return None,
        })
    }
}

impl Theme {
    /// The palette exported as Scratch Addons' editorTheme3 CSS variables.
    pub fn block_palette(&self) -> BlockPalette {
        let mut palette = match self.blocks {
            BlockTheme::Three | BlockTheme::Custom => THREE,
            BlockTheme::Dark => DARK,
            BlockTheme::HighContrast => HIGH_CONTRAST,
        };
        if self.mode == Mode::Dark {
            palette.insertion_marker = GUI_DARK.insertion_marker;
            palette.workspace = GUI_DARK.workspace;
            palette.toolbox_selected = GUI_DARK.toolbox_selected;
            palette.toolbox_text = GUI_DARK.toolbox_text;
            palette.toolbox = GUI_DARK.toolbox;
            palette.flyout = GUI_DARK.flyout;
            palette.scrollbar = GUI_DARK.scrollbar;
            palette.value_report_background = GUI_DARK.value_report_background;
            palette.value_report_border = GUI_DARK.value_report_border;
            palette.value_report_foreground = GUI_DARK.value_report_foreground;
            palette.context_menu_background = GUI_DARK.context_menu_background;
            palette.context_menu_border = GUI_DARK.context_menu_border;
            palette.context_menu_foreground = GUI_DARK.context_menu_foreground;
            palette.context_menu_active_background = GUI_DARK.context_menu_active_background;
            palette.context_menu_disabled_foreground = GUI_DARK.context_menu_disabled_foreground;
            palette.flyout_label_color = GUI_DARK.flyout_label_color;
            palette.checkbox_inactive_background = GUI_DARK.checkbox_inactive_background;
            palette.checkbox_inactive_border = GUI_DARK.checkbox_inactive_border;
            palette.button_border = GUI_DARK.button_border;
            palette.button_active_background = GUI_DARK.button_active_background;
            palette.button_foreground = GUI_DARK.button_foreground;
            palette.zoom_icon_filter = GUI_DARK.zoom_icon_filter;
            palette.grid_color = GUI_DARK.grid_color;
        }
        if matches!(self.accent, Accent::Red | Accent::Rainbow) {
            palette.checkbox_active_background = RED.checkbox_active_background;
            palette.checkbox_active_border = RED.checkbox_active_border;
        }
        palette
    }

    pub fn stage_block_palette(&self) -> BlockPalette {
        match self.blocks {
            BlockTheme::Three | BlockTheme::HighContrast => self.block_palette(),
            _ => Theme::default().block_palette(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_gui_and_accent_override_block_theme_tokens() {
        // scratch-gui lib/themes/index.js:116-122, gui/dark.js:50-72
        let dark_gui =
            Theme::new(Mode::Dark, Accent::Rainbow, BlockTheme::HighContrast).block_palette();
        assert_eq!(dark_gui.insertion_marker, hex(0xCCCCCC));
        assert_eq!(dark_gui.toolbox_text, hex(0xCCCCCC));
        assert_eq!(dark_gui.context_menu_border, hexa(0xFFFFFF26));
        assert_eq!(dark_gui.grid_color, hex(0x484848));
        // scratch-gui lib/themes/blocks/high-contrast.js:10-13, 91-94
        assert_eq!(dark_gui.motion.quaternary, hex(0xCCE1FF));
        assert_eq!(dark_gui.field_shadow, hexa(0xFFFFFF4D));
        assert_eq!(dark_gui.insertion_marker_opacity, 0.2);
        // scratch-gui lib/themes/accent/rainbow.js:23-24
        assert_eq!(dark_gui.checkbox_active_background, hex(0xFF4C4C));
        assert_eq!(dark_gui.checkbox_active_border, hex(0xCC3333));
    }

    #[test]
    fn more_category_colors_match_turbowarp_themes() {
        // Three (default): reference/scratch-gui/src/lib/themes/blocks/three.js
        for mode in [Mode::Light, Mode::Dark] {
            let three = Theme::new(mode, Accent::Red, BlockTheme::Three).block_palette();
            assert_eq!(
                three.more,
                BlockColors {
                    primary: Color32::from_rgb(0xFF, 0x66, 0x80),
                    secondary: Color32::from_rgb(0xFF, 0x4D, 0x6A),
                    tertiary: Color32::from_rgb(0xFF, 0x33, 0x55),
                    quaternary: Color32::from_rgb(0xFF, 0x33, 0x55),
                }
            );
            assert_eq!(three.text, Color32::from_rgb(0xFF, 0xFF, 0xFF));
            assert_eq!(three.text_field, Color32::from_rgb(0xFF, 0xFF, 0xFF));
            assert_eq!(three.text_field_text, Color32::from_rgb(0x57, 0x5E, 0x75));
        }

        // Dark: reference/scratch-gui/src/lib/themes/blocks/dark.js
        for mode in [Mode::Light, Mode::Dark] {
            let dark = Theme::new(mode, Accent::Red, BlockTheme::Dark).block_palette();
            assert_eq!(
                dark.more,
                BlockColors {
                    primary: Color32::from_rgb(0x33, 0x14, 0x19),
                    secondary: Color32::from_rgb(0x4C, 0x4C, 0x4C),
                    tertiary: Color32::from_rgb(0xFF, 0x66, 0x80),
                    quaternary: Color32::from_rgb(0xFF, 0x66, 0x80),
                }
            );
            assert_eq!(dark.text, Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0xB3));
            assert_eq!(dark.text_field, Color32::from_rgb(0x4C, 0x4C, 0x4C));
            assert_eq!(dark.text_field_text, Color32::from_rgb(0xE5, 0xE5, 0xE5));
        }

        // HighContrast: reference/scratch-gui/src/lib/themes/blocks/high-contrast.js
        for mode in [Mode::Light, Mode::Dark] {
            let hc = Theme::new(mode, Accent::Red, BlockTheme::HighContrast).block_palette();
            assert_eq!(
                hc.more,
                BlockColors {
                    primary: Color32::from_rgb(0xFF, 0x99, 0xAA),
                    secondary: Color32::from_rgb(0xFF, 0xCC, 0xD5),
                    tertiary: Color32::from_rgb(0xFF, 0x33, 0x55),
                    quaternary: Color32::from_rgb(0xFF, 0xE5, 0xEA),
                }
            );
            assert_eq!(hc.text, Color32::from_rgb(0x00, 0x00, 0x00));
            assert_eq!(hc.text_field, Color32::from_rgb(0xFF, 0xFF, 0xFF));
            assert_eq!(hc.text_field_text, Color32::from_rgb(0x00, 0x00, 0x00));
        }
    }
}
