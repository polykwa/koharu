//! The tagged blocks that keep text editable in Photoshop: type layers (`TySh`
//! with `EngineData`) and the stroke effect (`lfx2`).
//! Layouts follow Adobe's "Photoshop File Formats Specification" and, where
//! it is silent, ag-psd (`src/additionalInfo.ts`, `src/descriptor.ts`).

use koharu_renderer::ResolvedText;
use koharu_scene::{Align, Color, Direction, Frame as TextFrame, Text};
use kurbo::{Affine, Point, Rect};
use photocraft_psd::{
    TaggedBlock, VersionedDescriptor,
    descriptor::{Descriptor, Id, UnicodeString, Value},
};

use crate::engine_data::{self, Run, Shape};

/// A block whose length counts its padding: the spec rounds a block's length
/// up to an even byte count, and readers such as psd-tools skip exactly that
/// many bytes, so the zero that evens it out goes inside the data.
fn block(key: [u8; 4], mut data: Vec<u8>) -> TaggedBlock {
    if data.len() % 2 == 1 {
        data.push(0);
    }
    TaggedBlock::new(key, data)
}

fn versioned(descriptor: Descriptor) -> Vec<u8> {
    VersionedDescriptor::new(descriptor).to_bytes()
}

fn enumerated(type_id: &str, value: &str) -> Value {
    Value::Enumerated {
        type_id: Id::new(type_id),
        value: Id::new(value),
    }
}

fn unit(unit: &[u8; 4], value: f64) -> Value {
    Value::UnitFloat { unit: *unit, value }
}

/// A colour's alpha as a percentage, which a descriptor's colour leaves out.
fn opacity(color: Color) -> Value {
    unit(b"#Prc", f64::from(color.components[3]) * 100.0)
}

/// A colour as a descriptor holds it: red, green, and blue from 0 to 255.
fn rgb(color: Color) -> Value {
    let [red, green, blue, _] = color.components.map(|c| f64::from(c) * 255.0);
    Value::Descriptor(
        Descriptor::new("RGBC")
            .with("Rd  ", Value::Double(red))
            .with("Grn ", Value::Double(green))
            .with("Bl  ", Value::Double(blue)),
    )
}

const CR: u16 = b'\r' as u16;

/// Computes the Photoshop `BoxBounds` rectangle directly from Koharu's rendered
/// `text.lines` bounding box (preserving vertical centering inside bubbles and
/// boxes) and adds generous inline slack plus bottom slack so CoolType never
/// wraps a line early or clips the last line on "Update".
fn box_frame(text: &ResolvedText, vertical: bool) -> Rect {
    let mut base = text
        .lines
        .iter()
        .copied()
        .reduce(|a, b| a.union(b))
        .unwrap_or(text.frame);

    let max_size = text
        .runs
        .iter()
        .map(|run| f64::from(run.size))
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let pad_inline = (max_size * 2.0).max(24.0);
    let pad_block = (max_size * f64::from(text.line_height) * 0.5).max(8.0);

    if vertical {
        base.x0 -= pad_block;
        match text.align {
            Align::Center => {
                base.y0 -= pad_inline;
                base.y1 += pad_inline;
            }
            Align::Start | Align::Justify => base.y1 += pad_inline * 2.0,
            Align::End => base.y0 -= pad_inline * 2.0,
        }
    } else {
        base.y1 += pad_block;
        match (text.align, text.rtl) {
            (Align::Center, _) => {
                base.x0 -= pad_inline;
                base.x1 += pad_inline;
            }
            (Align::Start | Align::Justify, false) | (Align::End, true) => {
                base.x1 += pad_inline * 2.0;
            }
            (Align::End, false) | (Align::Start | Align::Justify, true) => {
                base.x0 -= pad_inline * 2.0;
            }
        }
    }
    base
}

/// A text's blocks as the renderer laid it out, which drew at least one
/// run: a type layer (`TySh`) holding its transform, a text descriptor with
/// the EngineData, and a warp descriptor; and, when every run shares one
/// stroke, an Outside stroke effect (`lfx2` with `FrFX`), how Photoshop
/// strokes type outside its glyphs as the renderer does. Strokes that differ
/// by span, ruby and emphasis marks, which Photoshop's type doesn't have, and
/// how a column's characters stand, whose `BaselineDirection` values aren't
/// known, stay in the pixels only.
pub(crate) fn type_layer(layer: &Text, text: &ResolvedText, index: i32) -> Vec<TaggedBlock> {
    let vertical = layer.direction == Direction::Vertical;
    // Point type hangs from where its first line stands, by its alignment;
    // paragraph and path frames write a box positioned at the laid-out text
    // with safe margins so CoolType keeps placement and line breaks on Update.
    let (frame, shape, anchor) = match layer.frame {
        TextFrame::Point => {
            let frame = text.frame;
            // A right-to-left paragraph's lines start on the right.
            let along = |start: f64, end: f64| match text.align {
                Align::Start | Align::Justify => start,
                Align::Center => (start + end) / 2.0,
                Align::End => end,
            };
            let baseline = f64::from(text.baseline);
            let anchor = if vertical {
                Point::new(baseline, along(frame.y0, frame.y1))
            } else if text.rtl {
                Point::new(along(frame.x1, frame.x0), baseline)
            } else {
                Point::new(along(frame.x0, frame.x1), baseline)
            };
            (frame, Shape::Point, anchor.to_vec2())
        }
        TextFrame::Box { .. } | TextFrame::Path { .. } => {
            let frame = box_frame(text, vertical);
            (
                frame,
                Shape::Box(frame.width(), frame.height()),
                frame.origin().to_vec2(),
            )
        }
    };

    // Emit Koharu's laid-out lines with explicit \r paragraph breaks (and any
    // added hyphens) while keeping StyleRun UTF-16 lengths aligned with /Text.
    let source = layer.content.text();
    let units: Vec<u16> = source.encode_utf16().collect();
    let mut drawn: Vec<_> = text.runs.iter().collect();
    drawn.sort_by_key(|run| run.range.start);
    let style_at = |u: usize| {
        drawn
            .partition_point(|run| run.range.start <= u)
            .saturating_sub(1)
    };
    let mut paragraphs = String::new();
    let mut run_spans: Vec<(usize, usize)> = Vec::new();
    let mut push_utf16 = |drawn_idx: usize, slice: &[u16]| {
        if slice.is_empty() {
            return;
        }
        paragraphs.push_str(&String::from_utf16_lossy(slice));
        match run_spans.last_mut() {
            Some((last_idx, last_len)) if *last_idx == drawn_idx => *last_len += slice.len(),
            _ => run_spans.push((drawn_idx, slice.len())),
        }
    };
    let fallback_range = [0..units.len()];
    let line_ranges = if text.line_ranges.is_empty() {
        &fallback_range[..]
    } else {
        &text.line_ranges[..]
    };
    for range in line_ranges {
        let start = range.start.min(units.len());
        let end = range.end.min(units.len()).max(start);
        let mut at = start;
        while at < end {
            let idx = style_at(at);
            let next = drawn
                .get(idx + 1)
                .map_or(end, |run| run.range.start.min(end))
                .max(at + 1)
                .min(end);
            push_utf16(idx, &units[at..next]);
            at = next;
        }
        let tail = style_at(end.saturating_sub(1).max(start));
        if end > start && text.hyphens.contains(&end) {
            push_utf16(tail, &[b'-' as u16]);
        }
        push_utf16(tail, &[CR]);
    }

    let mut fonts = vec!["AdobeInvisFont".to_owned()];
    let mut runs = Vec::new();
    for (drawn_idx, length) in run_spans {
        let run = drawn[drawn_idx];
        let font = if run.post_script_name.is_empty() {
            0
        } else {
            fonts
                .iter()
                .position(|name| *name == run.post_script_name)
                .unwrap_or_else(|| {
                    fonts.push(run.post_script_name.clone());
                    fonts.len() - 1
                })
        };
        let size = f64::from(run.size);
        runs.push(Run {
            length,
            font,
            faux_bold: run.faux_bold,
            faux_italic: run.faux_italic,
            size,
            leading: size * f64::from(text.line_height),
            fill: run.fill.components,
        });
    }
    let engine_data = engine_data::encode(&engine_data::Type {
        text: &paragraphs,
        runs: &runs,
        fonts: &fonts,
        align: text.align,
        rtl: text.rtl,
        leading: f64::from(text.line_height),
        vertical,
        shape,
    });

    let orientation = if vertical { "Vrtc" } else { "Hrzn" };
    let bounds = |class: &str| {
        let rect = frame - anchor;
        Value::Descriptor(
            Descriptor::new(class)
                .with("Left", unit(b"#Pnt", rect.x0))
                .with("Top ", unit(b"#Pnt", rect.y0))
                .with("Rght", unit(b"#Pnt", rect.x1))
                .with("Btom", unit(b"#Pnt", rect.y1)),
        )
    };
    let descriptor = Descriptor::new("TxLr")
        .with(
            "Txt ",
            Value::Text(UnicodeString::new_nul(&paragraphs[..paragraphs.len() - 1])),
        )
        .with("textGridding", enumerated("textGridding", "None"))
        .with("Ornt", enumerated("Ornt", orientation))
        .with("AntA", enumerated("Annt", "antiAliasSharp"))
        .with("bounds", bounds("bounds"))
        .with("boundingBox", bounds("boundingBox"))
        .with("TextIndex", Value::Integer(index))
        .with("EngineData", Value::RawData(engine_data));
    let warp = Descriptor::new("warp")
        .with("warpStyle", enumerated("warpStyle", "warpNone"))
        .with("warpValue", Value::Double(0.0))
        .with("warpPerspective", Value::Double(0.0))
        .with("warpPerspectiveOther", Value::Double(0.0))
        .with("warpRotate", enumerated("Ornt", orientation));
    // From the type's own coordinates, where its anchor is the origin, to
    // the page.
    let transform = Affine::from(layer.transform) * Affine::translate(anchor);
    let mut data = 1i16.to_be_bytes().to_vec();
    for coefficient in transform.as_coeffs() {
        data.extend(coefficient.to_be_bytes());
    }
    data.extend(50i16.to_be_bytes());
    data.extend(versioned(descriptor));
    data.extend(1i16.to_be_bytes());
    data.extend(versioned(warp));
    // Warped type keeps its warp's bounds here; Photoshop writes zeros for
    // type without a warp, as in ag-psd's test files.
    data.extend([0; 16]);

    let mut blocks = vec![block(*b"TySh", data)];
    let stroke = text.runs[0].stroke;
    if let Some((color, width)) = stroke
        && text.runs.iter().all(|run| run.stroke == stroke)
    {
        // An effect's size is in page pixels, where the renderer's stroke
        // grows with the layer's transform.
        let scale = transform.determinant().abs().sqrt();
        blocks.push(stroke_effect(color, f64::from(width) * scale));
    }
    blocks
}

fn stroke_effect(color: Color, width: f64) -> TaggedBlock {
    let stroke = Descriptor::new("FrFX")
        .with("enab", Value::Boolean(true))
        .with("present", Value::Boolean(true))
        .with("showInDialog", Value::Boolean(true))
        .with("Styl", enumerated("FStl", "OutF"))
        .with("PntT", enumerated("FrFl", "SClr"))
        .with("Md  ", enumerated("BlnM", "Nrml"))
        .with("Opct", opacity(color))
        .with("Sz  ", unit(b"#Pxl", width))
        .with("Clr ", rgb(color));
    let effects = Descriptor::new("null")
        .with("masterFXSwitch", Value::Boolean(true))
        .with("Scl ", unit(b"#Prc", 100.0))
        .with("FrFX", Value::Descriptor(stroke));
    let mut data = 0u32.to_be_bytes().to_vec();
    data.extend(versioned(effects));
    block(*b"lfx2", data)
}
