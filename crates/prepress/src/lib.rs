//! Layer L4: prepress. Imposition page order and sheet geometry; no PDF I/O.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod elements;
pub mod geometry;
pub mod impose;
pub mod json;
pub mod layout;
pub mod order;
pub mod placement;
pub mod template;

pub use geometry::{CropStyle, GutterInput, auto_gutter};
pub use impose::{PdfxStatus, PrepressError, cell_rects, impose, largest_page_mm, pdfx_status};
pub use layout::{Fit, Rotation, best_fit, creep_shift, sectioned_saddle_stitch};
pub use order::{Cell, Sheet, cut_and_collate, saddle_stitch, sequential};
