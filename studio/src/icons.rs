//! Official Google Material Symbols (Rounded) icons — Apache License 2.0.
//!
//! All PNGs under `studio/icons/material/` are white anti-aliased alpha masks
//! rasterized from Google Material Symbols so `egui::Image::tint` adapts each
//! icon seamlessly to button states and theme colors on both Linux and Windows.

use crate::theme;
use eframe::egui::{self, Color32, Rounding, Vec2};

/// Declares the `Icon` enum from one table: `Variant => "file_stem"`, where
/// `icons/material/<file_stem>.png` is the Material Symbols (Rounded, opsz 48,
/// wght 400, fill 0) glyph rasterized to a 48×48 white alpha mask with
/// `rsvg-convert` from `<file_stem>_48px.svg` of google/material-design-icons.
macro_rules! material_icons {
    ($($var:ident => $file:literal),* $(,)?) => {
        #[allow(dead_code)]
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum Icon {
            $($var),*
        }

        impl Icon {
            #[cfg(test)]
            pub const ALL: &'static [Icon] = &[$(Icon::$var),*];

            fn png_bytes(self) -> &'static [u8] {
                match self {
                    $(Icon::$var => include_bytes!(concat!("../icons/material/", $file, ".png"))),*
                }
            }

            fn cache_name(self) -> &'static str {
                match self {
                    $(Icon::$var => concat!("mat_", $file)),*
                }
            }
        }
    };
}

material_icons! {
    ViewInAr => "view_in_ar",
    Movie => "movie",
    Animation => "animation",
    Brush => "brush",
    Download => "download",
    Settings => "settings",
    PlayArrow => "play_arrow",
    Pause => "pause",
    ContentCut => "content_cut",
    ContentCopy => "content_copy",
    Add => "add",
    Delete => "delete",
    Save => "save",
    FolderOpen => "folder_open",
    Undo => "undo",
    Redo => "redo",
    Refresh => "refresh",
    OpenWith => "open_with",
    CenterFocusStrong => "center_focus_strong",
    MyLocation => "my_location",
    Videocam => "videocam",
    LightMode => "light_mode",
    Face => "face",
    AccessibilityNew => "accessibility_new",
    GridOn => "grid_on",
    Rotate360 => "icon_360",
    Visibility => "visibility",
    VisibilityOff => "visibility_off",
    Layers => "layers",
    Sync => "sync",
    Share => "share",
    AutoAwesome => "auto_awesome",
    Tune => "tune",
    Person => "person",
    Image => "image",
    Public => "public",
    Key => "key",
    Help => "help",
    Favorite => "favorite",
    Update => "update",
    Article => "article",
    VideoLibrary => "video_library",
    Groups => "groups",
    Skeleton => "skeleton",
    Texture => "texture",
    Lightbulb => "lightbulb",
    Landscape => "landscape",
    PhotoCamera => "photo_camera",
    NoteAdd => "note_add",
    SaveAs => "save_as",
    IosShare => "ios_share",
    Logout => "logout",
    PersonAdd => "person_add",
    Category => "category",
    DeployedCode => "deployed_code",
    UploadFile => "upload_file",
    Fullscreen => "fullscreen",
    LeftPanelOpen => "left_panel_open",
    LeftPanelClose => "left_panel_close",
    Terminal => "terminal",
    OpenInNew => "open_in_new",
    AspectRatio => "aspect_ratio",
    Palette => "palette",
    Home => "home",
    Translate => "translate",
    ZoomIn => "zoom_in",
    ZoomOut => "zoom_out",
    Build => "build",
    Info => "info",
    Forum => "forum",
    NewReleases => "new_releases",
    SkipPrevious => "skip_previous",
    SkipNext => "skip_next",
    ChevronLeft => "chevron_left",
    ChevronRight => "chevron_right",
    ExpandMore => "expand_more",
    Stop => "stop",
    FitScreen => "fit_screen",
    Height => "height",
    UnfoldMore => "unfold_more",
    UnfoldLess => "unfold_less",
    MoreVert => "more_vert",
    Warning => "warning",
    Close => "close",
    Check => "check",
    Edit => "edit",
    DockToBottom => "dock_to_bottom",
    Keyboard => "keyboard",
    ViewTimeline => "view_timeline",
    VideoSettings => "video_settings",
    VolumeUp => "volume_up",
    GraphicEq => "graphic_eq",
    Menu => "menu",
    Search => "search",
    VolumeOff => "volume_off",
    RestartAlt => "restart_alt",
    FirstPage => "first_page",
    LastPage => "last_page",
    Remove => "remove",
    Record => "fiber_manual_record",
    Star => "star",
    MusicNote => "music_note",
    SwapHoriz => "swap_horiz",
    MoreHoriz => "more_horiz",
    ExpandLess => "expand_less",
    ArrowForward => "arrow_forward",
    ArrowBack => "arrow_back",
    History => "history",
    DarkMode => "dark_mode",
    Folder => "folder",
    FilterList => "filter_list",
    Notifications => "notifications",
    CheckCircle => "check_circle",
    Error => "error",
    DragIndicator => "drag_indicator",
    Circle => "circle",
    Link => "link",
    KeyboardArrowLeft => "keyboard_arrow_left",
    KeyboardArrowRight => "keyboard_arrow_right",
    Tips => "tips_and_updates",
}

/// Lazily upload & cache a Material Symbol texture in egui's context memory.
pub fn texture(ctx: &egui::Context, icon: Icon) -> egui::TextureHandle {
    let id = egui::Id::new(("sof_material_icon", icon));
    if let Some(existing) = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return existing;
    }
    let color_img = match image::load_from_memory(icon.png_bytes()) {
        Ok(im) => {
            let rgba = im.to_rgba8();
            let (w, h) = rgba.dimensions();
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw())
        }
        Err(_) => egui::ColorImage::new([1, 1], Color32::WHITE),
    };
    let handle = ctx.load_texture(icon.cache_name(), color_img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
    handle
}

pub fn image(ctx: &egui::Context, icon: Icon, size: f32, tint: Color32) -> egui::Image<'static> {
    let tex = texture(ctx, icon);
    egui::Image::from_texture(&tex)
        .fit_to_exact_size(Vec2::splat(size))
        .tint(tint)
}

/// Icon size used inside every labelled button.
const BTN_ICON: f32 = 15.0;

fn sized(b: egui::Button<'static>) -> egui::Button<'static> {
    b.rounding(Rounding::same(6.0)).min_size(Vec2::new(0.0, theme::BTN_H))
}

pub fn button(ctx: &egui::Context, icon: Icon, label: &str) -> egui::Button<'static> {
    sized(egui::Button::image_and_text(
        image(ctx, icon, BTN_ICON, theme::TEXT_PRIMARY()),
        egui::RichText::new(label.to_string()).color(theme::TEXT_PRIMARY()),
    ))
}

/// Same size as [`button`]; kept so existing call sites read naturally.
pub fn small_button(ctx: &egui::Context, icon: Icon, label: &str) -> egui::Button<'static> {
    button(ctx, icon, label)
}

pub fn primary_button(ctx: &egui::Context, icon: Icon, label: &str) -> egui::Button<'static> {
    sized(
        egui::Button::image_and_text(
            image(ctx, icon, BTN_ICON, Color32::WHITE),
            egui::RichText::new(label.to_string()).color(Color32::WHITE).strong(),
        )
        .fill(theme::ACCENT_BLUE()),
    )
}

pub fn accent_button(ctx: &egui::Context, icon: Icon, label: &str) -> egui::Button<'static> {
    let ink = Color32::from_rgb(18, 16, 14);
    sized(
        egui::Button::image_and_text(
            image(ctx, icon, BTN_ICON, ink),
            egui::RichText::new(label.to_string()).color(ink).strong(),
        )
        .fill(theme::ACCENT_AMBER()),
    )
}

pub fn toggle_button(ctx: &egui::Context, active: bool, icon: Icon, label: &str) -> egui::Button<'static> {
    if active {
        primary_button(ctx, icon, label)
    } else {
        button(ctx, icon, label)
    }
}

pub fn small_toggle_button(ctx: &egui::Context, active: bool, icon: Icon, label: &str) -> egui::Button<'static> {
    toggle_button(ctx, active, icon, label)
}

#[allow(dead_code)]
pub fn icon_button(ctx: &egui::Context, icon: Icon, size: f32, tint: Color32) -> egui::Button<'static> {
    egui::Button::image(image(ctx, icon, size, tint))
        .rounding(Rounding::same(5.0))
        .min_size(Vec2::splat(theme::BTN_H - 4.0))
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn all_google_material_icons_decode_as_48x48_rgba() {
        for &ic in Icon::ALL {
            let im = image::load_from_memory(ic.png_bytes())
                .unwrap_or_else(|e| panic!("Failed to decode {:?}: {}", ic, e));
            let rgba = im.to_rgba8();
            assert_eq!(rgba.dimensions(), (48, 48), "icon {:?} must be 48x48", ic);
            let non_empty = rgba.pixels().any(|p| p.0[3] > 0);
            assert!(non_empty, "icon {:?} has all-zero alpha", ic);
        }
    }
}
