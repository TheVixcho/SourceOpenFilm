//! SourceOpenFilm component kit. Every page builds its UI from these pieces so
//! the whole app shares one look; sizes and colours come from `theme` tokens.
//!
//! | Module | Components |
//! | --- | --- |
//! | [`buttons`] | [`Btn`] (primary / secondary / ghost / danger / accent), [`icon_button`], [`icon_toggle`] |
//! | [`tabs`] | [`segmented`], [`tab_bar`], [`compact_tabs`], [`tab_dropdown`], UI scale, column clipping |
//! | [`layout`] | [`Section`], [`section_header`], [`card`], [`toolbar`], [`toolbar_divider`], [`page_header`], [`side_panel`], [`divider`] |
//! | [`props`] | [`property_row`], [`prop_slider`], [`prop_drag`], [`prop_vec3`], [`prop_toggle`], [`prop_color`], [`prop_combo`] |
//! | [`controls`] | [`toggle`], [`search_field`], [`chip`] |
//! | [`list`] | [`list_row`] |
//! | [`feedback`] | [`Tone`], [`hint`], [`badge`], [`empty_state`], [`overlay_pill`], [`status_dot`] |
//! | [`sheet`] | [`sheet`] (modal dialog with scrim) |
//! | [`transport`] | [`transport()`], [`timecode`] (playback controls for every timeline) |

#![allow(dead_code)]

pub mod buttons;
pub mod controls;
pub mod feedback;
#[cfg(test)]
mod guard;
pub mod layout;
pub mod list;
pub mod props;
pub mod sheet;
pub mod tabs;
pub mod transport;

#[allow(unused_imports)]
pub use buttons::*;
#[allow(unused_imports)]
pub use controls::*;
#[allow(unused_imports)]
pub use feedback::*;
#[allow(unused_imports)]
pub use layout::*;
#[allow(unused_imports)]
pub use list::*;
#[allow(unused_imports)]
pub use props::*;
#[allow(unused_imports)]
pub use sheet::*;
#[allow(unused_imports)]
pub use tabs::*;
#[allow(unused_imports)]
pub use transport::*;
