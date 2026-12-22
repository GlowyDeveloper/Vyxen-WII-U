use crate::Color;

/// #000000 / 0, 0, 0
pub const BLACK: Color = Color::from_rgb(0.0, 0.0, 0.0);

/// #FFFFFF / 255, 255, 255
pub const WHITE: Color = Color::from_rgb(1.0, 1.0, 1.0);

/// #808080 / 128, 128, 128
pub const GRAY: Color = Color::from_rgb(0.501961, 0.501961, 0.501961);

/// #454545 / 69, 69, 69
pub const DARK_GRAY: Color = Color::from_rgb(0.270588, 0.270588, 0.270588);

/// #D3D3D3 / 211, 211, 211
pub const LIGHT_GRAY: Color = Color::from_rgb(0.827451, 0.827451, 0.827451);

/// #C0C0C0 / 192, 192, 192
pub const SILVER: Color = Color::from_rgb(0.752941, 0.752941, 0.752941);

/// #FF0000 / 255, 0, 0
pub const RED: Color = Color::from_rgb(1.0, 0.0, 0.0);

/// #8B0000 / 139, 0, 0
pub const DARK_RED: Color = Color::from_rgb(0.545098, 0.0, 0.0);

/// #FFA500 / 255, 165, 0
pub const ORANGE: Color = Color::from_rgb(1.0, 0.647059, 0.0);

/// #FF8C00 / 255, 140, 0
pub const DARK_ORANGE: Color = Color::from_rgb(1.0, 0.54902, 0.0);

/// #FFD700 / 255, 215, 0
pub const GOLD: Color = Color::from_rgb(1.0, 0.843137, 0.0);

/// #FFFF00 / 255, 255, 0
pub const YELLOW: Color = Color::from_rgb(1.0, 1.0, 0.0);

/// #ADFF2F / 173, 255, 47
pub const GREEN_YELLOW: Color = Color::from_rgb(0.678431, 1.0, 0.184314);

/// #00FF00 / 0, 255, 0
pub const GREEN: Color = Color::from_rgb(0.0, 1.0, 0.0);

/// #32CD32 / 50, 205, 50
pub const LIME_GREEN: Color = Color::from_rgb(0.196078, 0.803922, 0.196078);

/// #006400 / 0, 100, 0
pub const DARK_GREEN: Color = Color::from_rgb(0.0, 0.392157, 0.0);

/// #00FFFF / 0, 255, 255
pub const CYAN: Color = Color::from_rgb(0.0, 1.0, 1.0);

/// #40E0D0 / 64, 224, 208
pub const TURQUOISE: Color = Color::from_rgb(0.25098, 0.878431, 0.815686);

/// #008B8B / 0, 139, 139
pub const DARK_CYAN: Color = Color::from_rgb(0.0, 0.545098, 0.545098);

/// #008080 / 0, 128, 128
pub const TEAL: Color = Color::from_rgb(0.0, 0.501961, 0.501961);

/// #87CEEB / 135, 206, 235
pub const LIGHT_BLUE: Color = Color::from_rgb(0.529412, 0.807843, 0.921569);

/// #0000FF / 0, 0, 255
pub const BLUE: Color = Color::from_rgb(0.0, 0.0, 1.0);

/// #00008B / 0, 0, 139
pub const DARK_BLUE: Color = Color::from_rgb(0.0, 0.0, 0.545098);

/// #000080 / 0, 0, 128
pub const NAVY: Color = Color::from_rgb(0.0, 0.0, 0.501961);

/// #8A2BE2 / 138, 43, 226
pub const BLUE_VIOLET: Color = Color::from_rgb(0.541176, 0.168627, 0.886275);

/// #4B0082 / 75, 0, 130
pub const INDIGO: Color = Color::from_rgb(0.294118, 0.0, 0.509804);

/// #800080 / 128, 0, 128
pub const PURPLE: Color = Color::from_rgb(0.501961, 0.0, 0.501961);

/// #9400D3 / 148, 0, 211
pub const DARK_VIOLET: Color = Color::from_rgb(0.580392, 0.0, 0.827451);

/// #FF00FF / 255, 0, 255
pub const PINK: Color = Color::from_rgb(1.0, 0.0, 1.0);

/// #FF69B4 / 255, 105, 180
pub const HOT_PINK: Color = Color::from_rgb(1.0, 0.411765, 0.705882);

/// #FFC0CB / 255, 192, 203
pub const LIGHT_PINK: Color = Color::from_rgb(1.0, 0.752941, 0.796078);

/// #A52A2A / 165, 42, 42
pub const BROWN: Color = Color::from_rgb(0.647059, 0.164706, 0.164706);

/// #D2B48C / 210, 180, 140
pub const TAN: Color = Color::from_rgb(0.823529, 0.705882, 0.54902);

/// #F5F5DC / 245, 245, 220
pub const BEIGE: Color = Color::from_rgb(0.960784, 0.960784, 0.862745);

/// #00000000 / 0, 0, 0, 0
pub const TRANSPARENT: Color = Color::from_rgba(0.0, 0.0, 0.0, 0.0);
