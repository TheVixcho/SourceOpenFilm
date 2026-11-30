//! Official Google Material Symbols (Rounded) icons — Apache License 2.0.
//!
//! All PNGs under `studio/icons/material/` are white anti-aliased alpha masks
//! rasterized from Google Material Symbols so `egui::Image::tint` adapts each
//! icon seamlessly to button states and theme colors on both Linux and Windows.

use crate::theme;
use eframe::egui::{self, Color32, Rounding, Vec2};

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Icon {
    ViewInAr,
    Movie,
    Animation,
    Brush,
    Download,
    Settings,
    PlayArrow,
    Pause,
    ContentCut,
    ContentCopy,
    Add,
    Delete,
    Save,
    FolderOpen,
    Undo,
    Redo,
    Refresh,
    OpenWith,
    CenterFocusStrong,
    MyLocation,
    Videocam,
    LightMode,
    Face,
    AccessibilityNew,
    GridOn,
    Rotate360,
    Visibility,
    VisibilityOff,
    Layers,
    Sync,
    Share,
    AutoAwesome,
    Tune,
    Person,
    Image,
    Public,
    Key,
    Help,
    Favorite,
    Update,
    Article,
}

impl Icon {
    #[cfg(test)]
    pub const ALL: &'static [Icon] = &[
        Icon::ViewInAr,
        Icon::Movie,
        Icon::Animation,
        Icon::Brush,
        Icon::Download,
        Icon::Settings,
        Icon::PlayArrow,
        Icon::Pause,
        Icon::ContentCut,
        Icon::ContentCopy,
        Icon::Add,
        Icon::Delete,
        Icon::Save,
        Icon::FolderOpen,
        Icon::Undo,
        Icon::Redo,
        Icon::Refresh,
        Icon::OpenWith,
        Icon::CenterFocusStrong,
        Icon::MyLocation,
        Icon::Videocam,
        Icon::LightMode,
        Icon::Face,
        Icon::AccessibilityNew,
        Icon::GridOn,
        Icon::Rotate360,
        Icon::Visibility,
        Icon::VisibilityOff,
        Icon::Layers,
        Icon::Sync,
        Icon::Share,
        Icon::AutoAwesome,
        Icon::Tune,
        Icon::Person,
        Icon::Image,
        Icon::Public,
        Icon::Key,
        Icon::Help,
        Icon::Favorite,
        Icon::Update,
        Icon::Article,
    ];

    fn png_bytes(self) -> &'static [u8] {
        match self {
            Icon::ViewInAr => include_bytes!("../icons/material/view_in_ar.png"),
            Icon::Movie => include_bytes!("../icons/material/movie.png"),
            Icon::Animation => include_bytes!("../icons/material/animation.png"),
            Icon::Brush => include_bytes!("../icons/material/brush.png"),
            Icon::Download => include_bytes!("../icons/material/download.png"),
            Icon::Settings => include_bytes!("../icons/material/settings.png"),
            Icon::PlayArrow => include_bytes!("../icons/material/play_arrow.png"),
            Icon::Pause => include_bytes!("../icons/material/pause.png"),
            Icon::ContentCut => include_bytes!("../icons/material/content_cut.png"),
            Icon::ContentCopy => include_bytes!("../icons/material/content_copy.png"),
            Icon::Add => include_bytes!("../icons/material/add.png"),
            Icon::Delete => include_bytes!("../icons/material/delete.png"),
            Icon::Save => include_bytes!("../icons/material/save.png"),
            Icon::FolderOpen => include_bytes!("../icons/material/folder_open.png"),
            Icon::Undo => include_bytes!("../icons/material/undo.png"),
            Icon::Redo => include_bytes!("../icons/material/redo.png"),
            Icon::Refresh => include_bytes!("../icons/material/refresh.png"),
            Icon::OpenWith => include_bytes!("../icons/material/open_with.png"),
            Icon::CenterFocusStrong => include_bytes!("../icons/material/center_focus_strong.png"),
            Icon::MyLocation => include_bytes!("../icons/material/my_location.png"),
            Icon::Videocam => include_bytes!("../icons/material/videocam.png"),
            Icon::LightMode => include_bytes!("../icons/material/light_mode.png"),
            Icon::Face => include_bytes!("../icons/material/face.png"),
            Icon::AccessibilityNew => include_bytes!("../icons/material/accessibility_new.png"),
            Icon::GridOn => include_bytes!("../icons/material/grid_on.png"),
            Icon::Rotate360 => include_bytes!("../icons/material/icon_360.png"),
            Icon::Visibility => include_bytes!("../icons/material/visibility.png"),
            Icon::VisibilityOff => include_bytes!("../icons/material/visibility_off.png"),
            Icon::Layers => include_bytes!("../icons/material/layers.png"),
            Icon::Sync => include_bytes!("../icons/material/sync.png"),
            Icon::Share => include_bytes!("../icons/material/share.png"),
            Icon::AutoAwesome => include_bytes!("../icons/material/auto_awesome.png"),
            Icon::Tune => include_bytes!("../icons/material/tune.png"),
            Icon::Person => include_bytes!("../icons/material/person.png"),
            Icon::Image => include_bytes!("../icons/material/image.png"),
            Icon::Public => include_bytes!("../icons/material/public.png"),
            Icon::Key => include_bytes!("../icons/material/key.png"),
            Icon::Help => include_bytes!("../icons/material/help.png"),
            Icon::Favorite => include_bytes!("../icons/material/favorite.png"),
            Icon::Update => include_bytes!("../icons/material/update.png"),
            Icon::Article => include_bytes!("../icons/material/article.png"),
        }
    }

    fn cache_name(self) -> &'static str {
        match self {
            Icon::ViewInAr => "mat_view_in_ar",
            Icon::Movie => "mat_movie",
            Icon::Animation => "mat_animation",
            Icon::Brush => "mat_brush",
            Icon::Download => "mat_download",
            Icon::Settings => "mat_settings",
            Icon::PlayArrow => "mat_play_arrow",
            Icon::Pause => "mat_pause",
            Icon::ContentCut => "mat_content_cut",
            Icon::ContentCopy => "mat_content_copy",
            Icon::Add => "mat_add",
            Icon::Delete => "mat_delete",
            Icon::Save => "mat_save",
            Icon::FolderOpen => "mat_folder_open",
            Icon::Undo => "mat_undo",
            Icon::Redo => "mat_redo",
            Icon::Refresh => "mat_refresh",
            Icon::OpenWith => "mat_open_with",
            Icon::CenterFocusStrong => "mat_center_focus_strong",
            Icon::MyLocation => "mat_my_location",
            Icon::Videocam => "mat_videocam",
            Icon::LightMode => "mat_light_mode",
            Icon::Face => "mat_face",
            Icon::AccessibilityNew => "mat_accessibility_new",
            Icon::GridOn => "mat_grid_on",
            Icon::Rotate360 => "mat_360",
            Icon::Visibility => "mat_visibility",
            Icon::VisibilityOff => "mat_visibility_off",
            Icon::Layers => "mat_layers",
            Icon::Sync => "mat_sync",
            Icon::Share => "mat_share",
            Icon::AutoAwesome => "mat_auto_awesome",
            Icon::Tune => "mat_tune",
            Icon::Person => "mat_person",
            Icon::Image => "mat_image",
            Icon::Public => "mat_public",
            Icon::Key => "mat_key",
            Icon::Help => "mat_help",
            Icon::Favorite => "mat_favorite",
            Icon::Update => "mat_update",
            Icon::Article => "mat_article",
        }
    }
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

pub fn button(ctx: &egui::Context, icon: Icon, label: &str) -> egui::Button<'static> {
    egui::Button::image_and_text(
        image(ctx, icon, 15.0, theme::TEXT_PRIMARY()),
        egui::RichText::new(label.to_string()).color(theme::TEXT_PRIMARY()),
    )
    .rounding(Rounding::same(6.0))
}

pub fn small_button(ctx: &egui::Context, icon: Icon, label: &str) -> egui::Button<'static> {
    egui::Button::image_and_text(
        image(ctx, icon, 13.0, theme::TEXT_PRIMARY()),
        egui::RichText::new(label.to_string()).small().color(theme::TEXT_PRIMARY()),
    )
    .small()
    .rounding(Rounding::same(5.0))
}

pub fn primary_button(ctx: &egui::Context, icon: Icon, label: &str) -> egui::Button<'static> {
    egui::Button::image_and_text(
        image(ctx, icon, 15.0, Color32::WHITE),
        egui::RichText::new(label.to_string()).color(Color32::WHITE).strong(),
    )
    .fill(theme::ACCENT_BLUE())
    .rounding(Rounding::same(6.0))
}

pub fn accent_button(ctx: &egui::Context, icon: Icon, label: &str) -> egui::Button<'static> {
    let ink = Color32::from_rgb(18, 16, 14);
    egui::Button::image_and_text(
        image(ctx, icon, 15.0, ink),
        egui::RichText::new(label.to_string()).color(ink).strong(),
    )
    .fill(theme::ACCENT_AMBER())
    .rounding(Rounding::same(6.0))
}

pub fn toggle_button(ctx: &egui::Context, active: bool, icon: Icon, label: &str) -> egui::Button<'static> {
    if active {
        primary_button(ctx, icon, label)
    } else {
        button(ctx, icon, label)
    }
}

pub fn small_toggle_button(ctx: &egui::Context, active: bool, icon: Icon, label: &str) -> egui::Button<'static> {
    if active {
        egui::Button::image_and_text(
            image(ctx, icon, 13.0, Color32::WHITE),
            egui::RichText::new(label.to_string()).small().color(Color32::WHITE).strong(),
        )
        .small()
        .fill(theme::ACCENT_BLUE())
        .rounding(Rounding::same(5.0))
    } else {
        small_button(ctx, icon, label)
    }
}

#[allow(dead_code)]
pub fn icon_button(ctx: &egui::Context, icon: Icon, size: f32, tint: Color32) -> egui::Button<'static> {
    egui::Button::image(image(ctx, icon, size, tint))
        .small()
        .rounding(Rounding::same(5.0))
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
