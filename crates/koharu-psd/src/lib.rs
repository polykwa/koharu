//! Writes a Koharu page as a minimal layered PSD with photocraft-psd:
//! a `Text` group holding only editable translated text layers above a single
//! flattened `Cleaning` raster layer.

mod blocks;
mod engine_data;

use koharu_renderer::{Drawn, Frame, Raster, Renderer, ResolvedText};
use koharu_scene::{Blend, Content, Layer, LayerId, PageId, Session, Text};
use photocraft_psd::{
    BlendMode, GroupSpec, LayerSpec, PixelData, PsdBuilder, PsdError, TaggedBlock,
};

/// The most pixels a PSD holds on a side; larger documents need PSB.
const MAX_SIDE: u32 = 30_000;
/// `lspf`'s "lock all" flag, as ag-psd reads it.
const LOCK_ALL: u32 = 0x8000_0000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Scene(#[from] koharu_scene::Error),

    #[error(transparent)]
    Render(#[from] anyhow::Error),

    #[error("the PSD couldn't be written")]
    Psd(#[from] PsdError),

    #[error("invalid path data: {0}")]
    Path(String),

    #[error("a {width}Ã—{height} page is larger than a PSD's {MAX_SIDE} pixels on a side")]
    TooLarge { width: u32, height: u32 },

    #[error("the rendered page has no {0}")]
    NotDrawn(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Retained for IPC/command signature compatibility; exported PSDs use the
/// fixed `Text` group and `Cleaning` raster layer names.
#[derive(Clone, Debug, serde::Deserialize, specta::Type)]
pub struct Labels {
    /// The page's background, the bottom pixel layer.
    pub background: String,
    /// A block's clean-up.
    pub cleanup: String,
    /// The hidden shape holding a balloon's outline.
    pub outline: String,
}

struct TextEntry<'a> {
    name: String,
    text: &'a Text,
    drawn: Drawn<'a>,
    resolved: &'a ResolvedText,
    opacity: u8,
    blend: Blend,
    locked: bool,
}

/// `page` as a minimal PSD (top to bottom in Photoshop):
/// 1. A `Text` group containing only editable translated text layers (`TySh` / `EngineData`).
/// 2. A single flattened `Cleaning` raster layer compositing the base page with
///    all cleaning, inpainting, fill, redraw, and manual raster edits.
/// 3. An `Original` raster layer holding the untouched source page image.
/// The page is rendered once, so call it off the UI thread.
pub fn export(
    session: &Session,
    renderer: &Renderer,
    page: PageId,
    _labels: &Labels,
) -> Result<Vec<u8>> {
    let project = session.project();
    let view = project.page(page)?;
    let (width, height) = (view.size.width, view.size.height);
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(Error::TooLarge { width, height });
    }
    let frame = renderer.render(session, page)?;

    let mut text_entries = Vec::new();
    let mut text_ids = Vec::new();
    collect_text_layers(&view.layers, &frame, &mut text_entries, &mut text_ids)?;

    let mut builder = PsdBuilder::new(width, height).resolution(72.0);

    // Bottom-most layer: `Original` (untouched source page image).
    let (orig_width, orig_height, orig_pixels) = match frame.background() {
        Some(background) => {
            let image = background.cropped().rasterize_rect(frame.area())?;
            (image.width(), image.height(), image.into_raw())
        }
        None => (width, height, vec![0; (width * height * 4) as usize]),
    };
    builder.push_layer(LayerSpec {
        name: "Original".to_owned(),
        left: 0,
        top: 0,
        width: orig_width,
        height: orig_height,
        pixels: PixelData::Rgba8(orig_pixels),
        blend_mode: BlendMode::Normal,
        opacity: 255,
        fill_opacity: None,
        visible: true,
        clipping: false,
        mask: None,
        extra_blocks: Vec::new(),
    });

    // Middle layer: `Cleaning` (base page + all non-text cleaning/raster/shape edits).
    let cleaning = frame.without(&text_ids).rasterize()?;
    builder.push_layer(LayerSpec {
        name: "Cleaning".to_owned(),
        left: cleaning.offset.x,
        top: cleaning.offset.y,
        width: cleaning.image.width(),
        height: cleaning.image.height(),
        pixels: PixelData::Rgba8(cleaning.image.into_raw()),
        blend_mode: BlendMode::Normal,
        opacity: 255,
        fill_opacity: None,
        visible: true,
        clipping: false,
        mask: None,
        extra_blocks: Vec::new(),
    });

    // Top group: `Text` containing only editable translated text layers.
    builder.begin_group(GroupSpec {
        name: "Text".to_owned(),
        blend_mode: BlendMode::PassThrough,
        opacity: 255,
        visible: true,
        open: true,
    });
    for (index, entry) in text_entries.into_iter().enumerate() {
        let mut blocks = blocks::type_layer(entry.text, entry.resolved, index as i32);
        if entry.locked {
            blocks.push(TaggedBlock::protection(LOCK_ALL));
        }
        push_text_leaf(&mut builder, entry, blocks)?;
    }
    builder.end_group()?;

    let composite = frame.rasterize()?;
    builder.composite(PixelData::Rgba8(composite.image.into_raw()));
    Ok(builder.build()?.to_bytes()?)
}

fn alpha(opacity: impl Into<f32>) -> u8 {
    (opacity.into() * 255.0).round() as u8
}

/// What a frame drew, which a render draws for every layer, the page's
/// background, and each translation; `what` names it when it's missing.
fn drawn<'f>(found: Option<Drawn<'f>>, what: impl FnOnce() -> String) -> Result<Drawn<'f>> {
    found.ok_or_else(|| Error::NotDrawn(what()))
}

/// Collects editable translated text layers in bottom-to-top scene order and
/// their `LayerId`s so `frame.without` excludes them from `Cleaning`.
fn collect_text_layers<'a>(
    layers: &'a [Layer],
    frame: &'a Frame,
    out: &mut Vec<TextEntry<'a>>,
    text_ids: &mut Vec<LayerId>,
) -> Result<()> {
    for layer in layers {
        match &layer.content {
            Content::Mask(_) | Content::Image(_) | Content::Raster(_) | Content::Shape(_) => {}
            Content::Group(_) | Content::Panel(_) | Content::Balloon(_) => {
                collect_text_layers(&layer.children, frame, out, text_ids)?;
            }
            Content::Block(block) => {
                let Some(text) = &block.translation else {
                    continue;
                };
                if text.content.text().trim().is_empty() {
                    continue;
                }
                let translation = drawn(frame.translation(layer.id), || {
                    format!("translation of block {}", layer.id)
                })?;
                let Some(resolved) = translation.text() else {
                    continue;
                };
                if resolved.runs.is_empty() {
                    continue;
                }
                text_ids.push(layer.id);
                out.push(TextEntry {
                    name: text.content.text(),
                    text,
                    drawn: translation,
                    resolved,
                    opacity: alpha(layer.opacity),
                    blend: layer.blend,
                    locked: layer.locked,
                });
            }
            Content::Text(text) => {
                if text.content.text().trim().is_empty() {
                    continue;
                }
                let text_drawn = drawn(frame.layer(layer.id), || format!("layer {}", layer.id))?;
                let Some(resolved) = text_drawn.text() else {
                    continue;
                };
                if resolved.runs.is_empty() {
                    continue;
                }
                text_ids.push(layer.id);
                let name = if layer.name.is_empty() {
                    text.content.text()
                } else {
                    layer.name.clone()
                };
                out.push(TextEntry {
                    name,
                    text,
                    drawn: text_drawn,
                    resolved,
                    opacity: alpha(layer.opacity),
                    blend: layer.blend,
                    locked: layer.locked,
                });
            }
        }
    }
    Ok(())
}

fn push_text_leaf(
    builder: &mut PsdBuilder,
    entry: TextEntry<'_>,
    blocks: Vec<TaggedBlock>,
) -> Result<()> {
    // Under a stroke effect the pixels are the glyphs alone, as
    // Photoshop draws the effect around them.
    let Raster { image, offset } = if blocks.iter().any(|block| &block.key == b"lfx2") {
        entry.drawn.unstroked().rasterize()?
    } else {
        entry.drawn.cropped().rasterize()?
    };
    let (width, height) = image.dimensions();
    builder.push_layer(LayerSpec {
        name: entry.name,
        left: offset.x,
        top: offset.y,
        width,
        height,
        pixels: PixelData::Rgba8(image.into_raw()),
        // Pass-through only means something for a group; a single layer
        // composites the same in normal.
        blend_mode: match entry.blend {
            Blend::PassThrough => BlendMode::Normal,
            blend => blend_mode(blend),
        },
        opacity: entry.opacity,
        fill_opacity: None,
        visible: entry.drawn.visible(),
        clipping: false,
        mask: None,
        extra_blocks: blocks,
    });
    Ok(())
}

fn blend_mode(blend: Blend) -> BlendMode {
    match blend {
        Blend::PassThrough => BlendMode::PassThrough,
        Blend::Normal => BlendMode::Normal,
        Blend::Multiply => BlendMode::Multiply,
        Blend::Screen => BlendMode::Screen,
        Blend::Overlay => BlendMode::Overlay,
        Blend::Darken => BlendMode::Darken,
        Blend::Lighten => BlendMode::Lighten,
        Blend::ColorDodge => BlendMode::ColorDodge,
        Blend::ColorBurn => BlendMode::ColorBurn,
        Blend::HardLight => BlendMode::HardLight,
        Blend::SoftLight => BlendMode::SoftLight,
        Blend::Difference => BlendMode::Difference,
        Blend::Exclusion => BlendMode::Exclusion,
        Blend::Hue => BlendMode::Hue,
        Blend::Saturation => BlendMode::Saturation,
        Blend::Color => BlendMode::Color,
        Blend::Luminosity => BlendMode::Luminosity,
    }
}
