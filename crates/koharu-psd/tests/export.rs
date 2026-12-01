//! Exporting a page and reading the PSD back with photocraft-psd: a `Text`
//! group (open/close `lsct` dividers) holding only editable translated text
//! layers above a flattened `Cleaning` raster layer and the untouched
//! `Original` source layer.

use std::io::Cursor;

use koharu_psd::{Labels, export};
use koharu_renderer::{Gpu, Renderer};
use koharu_scene::{Edit, Hash, Op, Session};
use photocraft_psd::{
    BlendMode, LayerRecord, MaskData, PsdFile, ResourceData, SectionType, Version,
    VersionedDescriptor, descriptor::Value, resources::ids,
};
use serde_json::{Value as Json, json};

fn labels() -> Labels {
    Labels {
        background: "Background".into(),
        cleanup: "Clean-up".into(),
        outline: "Balloon outline".into(),
    }
}

fn block(name: &str, x: f64, source: &str) -> Json {
    json!({"kind": "block", "name": name, "source": {
        "frame": {"box": {"bounds": {"x": x, "y": 20.0, "width": 30.0, "height": 40.0}}},
        "content": source, "direction": "vertical", "language": "ja",
    }})
}

fn translate(block: &str, text: &str, x: f64) -> [Json; 2] {
    [
        json!({"op": "set_text", "layer": block, "text": text}),
        json!({"op": "update_layer", "layer": block, "patch": {"translation": {
            "language": "en", "style": {"chars": {"size": 12.0}},
            "frame": {"box": {"bounds": {"x": x, "y": 20.0, "width": 40.0, "height": 40.0}}},
        }}}),
    ]
}

/// A 200×200 page made from a scan: masked paint, a manual raster brush edit,
/// a group with a mask holding a shape and paragraph text, hidden point text
/// on two lines in two sizes with a stroke, a panel holding a balloon with two
/// translated blocks, a free translated block, an untranslated block with
/// clean-up, and an empty-translation block.
fn poster() -> (tempfile::TempDir, Session, koharu_scene::PageId) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let mut session = Session::create(dir.path().join("test.khr"), koharu_scene::Meta::default())
        .expect("a project");
    let mut scan = Vec::new();
    image::RgbaImage::from_pixel(200, 200, image::Rgba([240, 240, 240, 255]))
        .write_to(&mut Cursor::new(&mut scan), image::ImageFormat::Png)
        .expect("a PNG");
    let file = Hash::of(&scan);
    let white = [1.0, 1.0, 1.0, 1.0];
    let red = [200u8, 30, 30, 255].repeat(64 * 64);
    let blue = [30u8, 80, 220, 255].repeat(20 * 20);
    let band = vec![255u8; 200 * 64];
    let clean = vec![255u8; 30 * 40 * 4];
    let glyphs = vec![255u8; 30 * 40];
    let untran_clean = vec![255u8; 20 * 20 * 4];
    let untran_mask = vec![255u8; 20 * 20];
    let mut ops: Vec<Json> = vec![
        json!({"op": "add_file", "bytes": scan}),
        json!({"op": "add_page", "id": "$page", "index": 0, "background": file}),
        json!({"op": "add_layer", "id": "$paint", "page": "$page", "index": 0, "layer": {
            "kind": "raster", "name": "Paint", "opacity": 0.5, "blend": "multiply",
        }}),
        json!({"op": "write_pixels", "layer": "$paint", "rect": {"x": 0, "y": 0, "width": 64, "height": 64}, "pixels": red}),
        json!({"op": "add_layer", "id": "$keep", "page": "$page", "parent": "$paint", "index": 0, "layer": {"kind": "mask"}}),
        json!({"op": "write_pixels", "layer": "$keep", "rect": {"x": 0, "y": 0, "width": 48, "height": 64}, "pixels": vec![255u8; 48 * 64]}),
        json!({"op": "add_layer", "id": "$trim", "page": "$page", "parent": "$paint", "index": 1, "layer": {"kind": "mask", "mode": "subtract"}}),
        json!({"op": "write_pixels", "layer": "$trim", "rect": {"x": 32, "y": 0, "width": 32, "height": 64}, "pixels": vec![255u8; 32 * 64]}),
        json!({"op": "add_layer", "id": "$brush", "page": "$page", "index": 1, "layer": {
            "kind": "raster", "name": "Brush",
        }}),
        json!({"op": "write_pixels", "layer": "$brush", "rect": {"x": 170, "y": 140, "width": 20, "height": 20}, "pixels": blue}),
        json!({"op": "add_layer", "id": "$balloon", "page": "$page", "index": 2, "layer": {"kind": "group", "name": "Balloon"}}),
        json!({"op": "add_layer", "page": "$page", "parent": "$balloon", "index": 0, "layer": {
            "kind": "shape", "name": "Outline", "path": "M40 100 A60 40 0 1 0 160 100 A60 40 0 1 0 40 100 Z",
            "fill": white, "stroke": {"color": [0.0, 0.0, 0.0, 1.0], "width": 2.0},
        }}),
        json!({"op": "add_layer", "page": "$page", "parent": "$balloon", "index": 1, "layer": {
            "kind": "text", "name": "Line", "content": "HELLO THERE", "language": "en",
            "style": {"chars": {"size": 20.0}, "align": "center", "line_height": 1.35},
            "frame": {"box": {"bounds": {"x": 60.0, "y": 80.0, "width": 80.0, "height": 40.0}}},
        }}),
        json!({"op": "add_layer", "id": "$cut", "page": "$page", "parent": "$balloon", "index": 0, "layer": {"kind": "mask"}}),
        json!({"op": "write_pixels", "layer": "$cut", "rect": {"x": 0, "y": 64, "width": 200, "height": 64}, "pixels": band}),
        json!({"op": "add_layer", "page": "$page", "index": 3, "layer": {
            "kind": "text", "name": "Sign", "visible": false, "language": "en",
            "transform": [[1.0, 0.0, 20.0], [0.0, 1.0, 160.0]],
            "style": {"chars": {"stroke": white, "stroke_width": 2.0}},
            "content": [{"insert": "BIG\r\n", "attributes": {"size": 24.0}}, {"insert": "small", "attributes": {"size": 12.0}}],
        }}),
        json!({"op": "add_layer", "id": "$panel", "page": "$page", "index": 4, "layer": {"kind": "panel", "name": "Panel", "outline": "M100 0 H200 V100 H100 Z"}}),
        json!({"op": "add_layer", "id": "$speech", "page": "$page", "parent": "$panel", "index": 0, "layer": {"kind": "balloon", "name": "Speech", "outline": "M110 10 H190 V90 H110 Z"}}),
        json!({"op": "add_layer", "id": "$first", "page": "$page", "parent": "$speech", "index": 0, "layer": block("First", 150.0, "最初")}),
        json!({"op": "add_layer", "id": "$second", "page": "$page", "parent": "$speech", "index": 1, "layer": block("Second", 115.0, "二番目")}),
        json!({"op": "add_layer", "id": "$free", "page": "$page", "index": 5, "layer": block("Free", 10.0, "自由")}),
        json!({"op": "add_layer", "id": "$untranslated", "page": "$page", "index": 6, "layer": block("Untranslated", 10.0, "未翻訳")}),
        json!({"op": "add_layer", "id": "$empty", "page": "$page", "index": 7, "layer": block("Empty", 50.0, "空")}),
        json!({"op": "write_pixels", "layer": "$first.cleanup", "rect": {"x": 150, "y": 20, "width": 30, "height": 40}, "pixels": clean}),
        json!({"op": "write_pixels", "layer": "$first.mask", "rect": {"x": 150, "y": 20, "width": 30, "height": 40}, "pixels": glyphs}),
        json!({"op": "write_pixels", "layer": "$untranslated.cleanup", "rect": {"x": 10, "y": 140, "width": 20, "height": 20}, "pixels": untran_clean}),
        json!({"op": "write_pixels", "layer": "$untranslated.mask", "rect": {"x": 10, "y": 140, "width": 20, "height": 20}, "pixels": untran_mask}),
    ];
    ops.extend(translate("$first", "First line", 145.0));
    ops.extend(translate("$second", "Second line", 110.0));
    ops.extend(translate("$free", "Free line", 5.0));
    ops.extend(translate("$empty", "", 50.0));
    // Locked last: a locked layer takes no more writes.
    ops.push(json!({"op": "update_layer", "layer": "$paint", "patch": {"locked": true}}));
    let change = session
        .apply(Edit {
            label: "test".into(),
            ops: ops
                .into_iter()
                .map(|op| serde_json::from_value::<Op>(op).expect("a valid op"))
                .collect(),
        })
        .expect("an edit");
    (dir, session, change.pages.added[0])
}

fn record<'a>(file: &'a PsdFile, name: &str) -> &'a LayerRecord {
    file.layers()
        .iter()
        .find(|record| record.name() == name)
        .expect("a record of that name")
}

/// A type layer's 6-element affine transform `[xx, xy, yx, yy, tx, ty]`.
fn type_transform(record: &LayerRecord) -> [f64; 6] {
    let data = &record.block(b"TySh").expect("a type layer").data;
    let mut out = [0.0; 6];
    for (i, slot) in out.iter_mut().enumerate() {
        let start = 2 + i * 8;
        *slot = f64::from_be_bytes(data[start..start + 8].try_into().expect("f64"));
    }
    out
}

/// A type layer's text descriptor: after the version, the transform, and the
/// text version.
fn type_text(record: &LayerRecord) -> VersionedDescriptor {
    let data = &record.block(b"TySh").expect("a type layer").data;
    VersionedDescriptor::parse_prefix(&data[2 + 48 + 2..])
        .expect("a descriptor")
        .0
}

fn words(record: &LayerRecord) -> String {
    let text = type_text(record);
    let Some(Value::Text(content)) = text.descriptor.get("Txt ") else {
        panic!("no text");
    };
    content.to_string_lossy()
}

fn engine_data(record: &LayerRecord) -> String {
    let text = type_text(record);
    let Some(Value::RawData(bytes)) = text.descriptor.get("EngineData") else {
        panic!("no EngineData");
    };
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn a_page_exports_as_text_group_cleaning_and_original_layers() {
    let (_dir, session, page) = poster();
    // Installed fonts only, so the test downloads none.
    let renderer = Renderer::new();
    if let Err(error) = Gpu::get() {
        eprintln!("skipped without a GPU: {error}");
        return;
    }
    let bytes = export(&session, &renderer, page, &labels()).expect("a PSD");
    let file = PsdFile::from_bytes(&bytes).expect("it reads back");
    assert_eq!((file.header.width, file.header.height), (200, 200));
    assert_eq!(file.has_real_merged_data(), Some(true));

    // Verify 72 PPI ResolutionInfo so FontSize and BoxBounds stay 1:1 with pixels.
    let resolution = file
        .resources
        .iter()
        .find(|resource| resource.id == ids::RESOLUTION_INFO)
        .and_then(|resource| resource.parsed())
        .expect("resolution info")
        .expect("valid resolution info");
    let ResourceData::ResolutionInfo(res) = resolution else {
        panic!("unexpected resource variant");
    };
    assert_eq!(res.h_res(), 72.0);
    assert_eq!(res.v_res(), 72.0);

    // Bottom to top in PSD binary order: `Original`, `Cleaning`, then the
    // `Text` group containing only translated text layers.
    let names: Vec<String> = file.layers().iter().map(LayerRecord::name).collect();
    assert_eq!(
        names,
        [
            "Original",
            "Cleaning",
            "</Layer group>",
            "Line",
            "Sign",
            "First line",
            "Second line",
            "Free line",
            "Text",
        ]
    );

    // Top-to-bottom Photoshop layer stack order.
    let top_to_bottom: Vec<String> = file.layers().iter().rev().map(LayerRecord::name).collect();
    assert_eq!(
        top_to_bottom,
        [
            "Text",
            "Free line",
            "Second line",
            "First line",
            "Sign",
            "Line",
            "</Layer group>",
            "Cleaning",
            "Original",
        ]
    );

    // Proper PSD `lsct` open/close section divider blocks for `Text`.
    let text_group = record(&file, "Text");
    assert_eq!(text_group.section_type(), SectionType::OpenFolder);
    assert_eq!(text_group.blend_mode, BlendMode::PassThrough);
    assert!(text_group.is_visible());
    assert!(text_group.block(b"lsct").is_some());

    let group_end = record(&file, "</Layer group>");
    assert_eq!(group_end.section_type(), SectionType::BoundingDivider);
    assert!(group_end.block(b"lsct").is_some());

    // Source OCR, untranslated, empty, mask, and helper layers must not exist.
    for forbidden in [
        "Background",
        "Paint",
        "Brush",
        "Outline",
        "Balloon",
        "Balloon outline",
        "Clean-up",
        "Panel",
        "Speech",
        "最初",
        "二番目",
        "自由",
        "未翻訳",
        "空",
    ] {
        assert!(
            !names.iter().any(|name| name == forbidden),
            "unexpected layer {forbidden:?} in {names:?}"
        );
    }

    // Bottom-most `Original` layer: untouched raw scan pixels.
    let original = record(&file, "Original");
    assert!(original.is_visible());
    assert_eq!(
        (original.blend_mode, original.opacity),
        (BlendMode::Normal, 255)
    );
    assert!(original.block(b"TySh").is_none());
    assert!(matches!(original.mask, MaskData::None));
    assert_eq!(
        (
            original.rect.left,
            original.rect.top,
            original.rect.right,
            original.rect.bottom
        ),
        (0, 0, 200, 200)
    );
    let orig_r = original.decode_channel(0, 8, Version::Psd).expect("red");
    let orig_g = original.decode_channel(1, 8, Version::Psd).expect("green");
    let orig_b = original.decode_channel(2, 8, Version::Psd).expect("blue");
    let orig_pixel = |x: usize, y: usize| {
        let i = y * 200 + x;
        [orig_r[i], orig_g[i], orig_b[i]]
    };
    for (x, y) in [
        (10, 10),
        (40, 10),
        (180, 150),
        (20, 150),
        (165, 40),
        (100, 100),
        (190, 190),
    ] {
        assert_eq!(orig_pixel(x, y), [240, 240, 240]);
    }

    // Middle `Cleaning` raster layer: base scan + cleaning + masked paint +
    // manual brush + outline, and NO translated text baked in.
    let cleaning = record(&file, "Cleaning");
    assert!(cleaning.is_visible());
    assert_eq!(
        (cleaning.blend_mode, cleaning.opacity),
        (BlendMode::Normal, 255)
    );
    assert!(cleaning.block(b"TySh").is_none());
    assert!(cleaning.block(b"vmsk").is_none());
    assert!(cleaning.block(b"SoCo").is_none());
    assert!(matches!(cleaning.mask, MaskData::None));
    assert_eq!(
        (
            cleaning.rect.left,
            cleaning.rect.top,
            cleaning.rect.right,
            cleaning.rect.bottom
        ),
        (0, 0, 200, 200)
    );
    let r = cleaning.decode_channel(0, 8, Version::Psd).expect("red");
    let g = cleaning.decode_channel(1, 8, Version::Psd).expect("green");
    let b = cleaning.decode_channel(2, 8, Version::Psd).expect("blue");
    let pixel = |x: usize, y: usize| {
        let i = y * 200 + x;
        [r[i], g[i], b[i]]
    };
    assert_eq!(pixel(190, 190), [240, 240, 240]);
    // Masked multiply paint at (10, 10) vs subtracted mask at (40, 10).
    let painted = pixel(10, 10);
    assert!(
        painted[0] > painted[1] && painted[0] > painted[2],
        "{painted:?}"
    );
    assert_eq!(pixel(40, 10), [240, 240, 240]);
    // Manual raster brush edit.
    assert_eq!(pixel(180, 150), [30, 80, 220]);
    // Untranslated block's cleanup still composited into Cleaning.
    assert_eq!(pixel(20, 150), [255, 255, 255]);
    // Translated block's cleanup composited, and "First line" text NOT baked in.
    assert_eq!(pixel(165, 40), [255, 255, 255]);
    // Balloon outline fill composited inside mask, and "HELLO THERE" NOT baked in.
    assert_eq!(pixel(100, 100), [255, 255, 255]);

    // Editable translated text metadata (`TySh` / `EngineData`) preserved with
    // Explicit \r line breaks, leading, scale, tracking, /AutoHyphenate false,
    // and lines-anchored BoxBounds with horizontal & bottom slack.
    let line = record(&file, "Line");
    assert!(line.is_visible());
    assert_eq!(words(line), "HELLO\rTHERE");
    let data = engine_data(line);
    assert!(
        data.contains("/ShapeType 1")
            && data.contains("/Justification 2")
            && data.contains("/AutoHyphenate false")
            && !data.contains("/AutoHyphenate true")
            && data.contains("/AutoLeading false")
            && data.contains("/Leading ")
            && data.contains("/HorizontalScale 1.0")
            && data.contains("/VerticalScale 1.0")
            && data.contains("/Tracking 0")
            && data.contains("/BaselineShift 0.0"),
        "{data}"
    );
    let parse_runs = |src: &str, index: usize| -> Vec<i32> {
        let section = src
            .split("/RunLengthArray")
            .nth(index)
            .expect("run lengths");
        let inner = section
            .trim_start()
            .strip_prefix('[')
            .and_then(|rest| rest.split(']').next())
            .expect("run length array");
        inner
            .split_whitespace()
            .map(|token| token.parse::<i32>().expect("run length integer"))
            .collect()
    };
    assert_eq!(parse_runs(&data, 1), vec![6, 6], "{data}");
    assert_eq!(parse_runs(&data, 2), vec![12], "{data}");
    // BoxBounds for centered `Line` (centered at x=100) adds symmetric
    // horizontal slack and bottom slack while preserving center x=100.
    let bounds_line = data
        .lines()
        .find(|l| l.contains("/BoxBounds"))
        .expect("BoxBounds");
    let nums: Vec<f64> = bounds_line
        .split(['[', ']'])
        .nth(1)
        .expect("array")
        .split_whitespace()
        .map(|s| s.parse().expect("f64"))
        .collect();
    assert!(nums[2] > 80.0 && nums[3] > 40.0, "BoxBounds={nums:?}");
    let transform = type_transform(line);
    let center_x = transform[4] + nums[2] * 0.5;
    assert!((center_x - 100.0).abs() < 1e-3, "center_x={center_x}");

    // Two sizes make two style runs, which reach the closing paragraph mark;
    // the \r\n is one paragraph mark.
    let sign = record(&file, "Sign");
    assert!(!sign.is_visible());
    assert!(sign.block(b"lfx2").is_some());
    let red = sign.decode_channel(0, 8, Version::Psd).expect("pixels");
    assert!(
        red.iter().all(|&value| value < 128),
        "a stroke is in the pixels"
    );
    let data = engine_data(sign);
    let para_runs = data.split("/RunLengthArray").nth(1).expect("para runs");
    assert!(para_runs.trim_start().starts_with("[ 4 6 ]"), "{para_runs}");
    let style_runs = data.split("/RunLengthArray").nth(2).expect("style runs");
    assert!(
        style_runs.trim_start().starts_with("[ 4 6 ]"),
        "{style_runs}"
    );
    assert!(data.contains("/ShapeType 0"));
    assert!(data.contains("/AutoLeading false"));
    assert!(data.contains("/Leading 28.8"));
    assert!(data.contains("/Leading 14.4"));

    for translation in ["First line", "Second line", "Free line"] {
        let record = record(&file, translation);
        assert!(record.is_visible());
        assert_eq!(words(record).replace('\r', " "), translation);
        let data = engine_data(record);
        assert!(data.contains("/AutoHyphenate false"), "{data}");
        let size: f64 = data
            .split("/FontSize ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|num| num.parse().ok())
            .expect("font size");
        let leading: f64 = data
            .split("/Leading ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|num| num.parse().ok())
            .expect("leading");
        assert!(
            size > 0.0 && size <= 12.0,
            "unexpected font size {size}: {data}"
        );
        assert!(
            (leading - size * 1.2).abs() < 1e-3,
            "expected leading {leading} to match size {size} * 1.2: {data}"
        );
        assert!(data.contains("/AutoLeading false"), "{data}");
        assert!(data.contains("/HorizontalScale 1.0"), "{data}");
        assert!(data.contains("/VerticalScale 1.0"), "{data}");
        assert!(data.contains("/Tracking 0"), "{data}");
        assert!(data.contains("/FontSet"), "{data}");
    }
}

#[test]
fn a_page_without_translations_exports_empty_text_group_cleaning_and_original() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let mut session = Session::create(dir.path().join("empty.khr"), koharu_scene::Meta::default())
        .expect("a project");
    let mut scan = Vec::new();
    image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 200, 200, 255]))
        .write_to(&mut Cursor::new(&mut scan), image::ImageFormat::Png)
        .expect("a PNG");
    let file = Hash::of(&scan);
    let ops: Vec<Op> = vec![
        json!({"op": "add_file", "bytes": scan}),
        json!({"op": "add_page", "id": "$page", "index": 0, "background": file}),
        json!({"op": "add_layer", "id": "$raw", "page": "$page", "index": 0, "layer": block("Raw", 8.0, "原文")}),
        json!({"op": "write_pixels", "layer": "$raw.cleanup", "rect": {"x": 8, "y": 20, "width": 16, "height": 16}, "pixels": vec![255u8; 16 * 16 * 4]}),
        json!({"op": "write_pixels", "layer": "$raw.mask", "rect": {"x": 8, "y": 20, "width": 16, "height": 16}, "pixels": vec![255u8; 16 * 16]}),
    ]
    .into_iter()
    .map(|op| serde_json::from_value(op).expect("a valid op"))
    .collect();
    let change = session
        .apply(Edit {
            label: "untranslated".into(),
            ops,
        })
        .expect("an edit");
    let renderer = Renderer::new();
    if let Err(error) = Gpu::get() {
        eprintln!("skipped without a GPU: {error}");
        return;
    }
    let bytes = export(&session, &renderer, change.pages.added[0], &labels()).expect("a PSD");
    let psd = PsdFile::from_bytes(&bytes).expect("it reads back");
    let names: Vec<String> = psd.layers().iter().map(LayerRecord::name).collect();
    assert_eq!(names, ["Original", "Cleaning", "</Layer group>", "Text"]);
}

#[test]
fn utf16_run_lengths_handle_crlf_and_surrogate_pairs() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let mut session = Session::create(dir.path().join("utf16.khr"), koharu_scene::Meta::default())
        .expect("a project");
    let ops: Vec<Op> = vec![
        json!({"op": "add_page", "id": "$page", "index": 0, "size": {"width": 200, "height": 200}}),
        json!({"op": "add_layer", "page": "$page", "index": 0, "layer": {
            "kind": "text", "name": "Emoji", "language": "en",
            "frame": {"box": {"bounds": {"x": 10.0, "y": 10.0, "width": 120.0, "height": 80.0}}},
            "content": [
                {"insert": "Hi \u{1F44B}\r\n", "attributes": {"size": 16.0}},
                {"insert": "Next", "attributes": {"size": 14.0}}
            ],
        }}),
    ]
    .into_iter()
    .map(|op| serde_json::from_value(op).expect("a valid op"))
    .collect();
    let change = session
        .apply(Edit {
            label: "utf16".into(),
            ops,
        })
        .expect("an edit");
    let renderer = Renderer::new();
    if let Err(error) = Gpu::get() {
        eprintln!("skipped without a GPU: {error}");
        return;
    }
    let bytes = export(&session, &renderer, change.pages.added[0], &labels()).expect("a PSD");
    let psd = PsdFile::from_bytes(&bytes).expect("it reads back");
    let emoji = record(&psd, "Emoji");
    let data = engine_data(emoji);
    // "Hi 👋\rNext\r": 'H'(1) 'i'(1) ' '(1) '👋'(2) '\r'(1) = 6; 'N'(1) 'e'(1) 'x'(1) 't'(1) '\r'(1) = 5.
    // Emoji fallback may split the StyleRun across fonts while preserving total UTF-16 length 11.
    let parse_runs = |index: usize| -> Vec<i32> {
        let section = data
            .split("/RunLengthArray")
            .nth(index)
            .expect("run lengths");
        let inner = section
            .trim_start()
            .strip_prefix('[')
            .and_then(|rest| rest.split(']').next())
            .expect("run length array");
        inner
            .split_whitespace()
            .map(|token| token.parse::<i32>().expect("run length integer"))
            .collect()
    };
    let para_runs = parse_runs(1);
    assert_eq!(para_runs, vec![6, 5], "{data}");
    let style_runs = parse_runs(2);
    assert!(style_runs.len() >= 2, "{style_runs:?}");
    assert_eq!(style_runs.iter().sum::<i32>(), 11, "{style_runs:?}");
}

#[test]
fn wrapped_and_hyphenated_lines_emit_explicit_breaks_and_matching_runs() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let mut session = Session::create(dir.path().join("wraps.khr"), koharu_scene::Meta::default())
        .expect("a project");
    let ops: Vec<Op> = vec![
        json!({"op": "add_page", "id": "$page", "index": 0, "size": {"width": 300, "height": 300}}),
        // Narrow centered box forces hyphenation on a long English word and vertical centering.
        json!({"op": "add_layer", "page": "$page", "index": 0, "layer": {
            "kind": "text", "name": "Hyphen", "language": "en",
            "style": {"chars": {"family": "Arial", "size": 24.0}, "align": "center", "line_height": 1.6},
            "frame": {"box": {"bounds": {"x": 50.0, "y": 40.0, "width": 120.0, "height": 220.0}, "anchor": "center"}},
            "content": "Incomprehensibilities",
        }}),
        // Soft-wrapped multi-word English text in a box with explicit line_height.
        json!({"op": "add_layer", "page": "$page", "index": 1, "layer": {
            "kind": "text", "name": "Wrapped", "language": "en",
            "style": {"chars": {"family": "Arial", "size": 20.0}, "align": "start", "line_height": 1.45},
            "frame": {"box": {"bounds": {"x": 20.0, "y": 20.0, "width": 95.0, "height": 140.0}}},
            "content": "Hello world today",
        }}),
    ]
    .into_iter()
    .map(|op| serde_json::from_value(op).expect("a valid op"))
    .collect();
    let change = session
        .apply(Edit {
            label: "wraps".into(),
            ops,
        })
        .expect("an edit");
    let renderer = Renderer::new();
    if let Err(error) = Gpu::get() {
        eprintln!("skipped without a GPU: {error}");
        return;
    }
    let bytes = export(&session, &renderer, change.pages.added[0], &labels()).expect("a PSD");
    let psd = PsdFile::from_bytes(&bytes).expect("it reads back");

    let parse_runs = |src: &str, index: usize| -> Vec<i32> {
        let section = src
            .split("/RunLengthArray")
            .nth(index)
            .expect("run lengths");
        let inner = section
            .trim_start()
            .strip_prefix('[')
            .and_then(|rest| rest.split(']').next())
            .expect("run length array");
        inner
            .split_whitespace()
            .map(|token| token.parse::<i32>().expect("run length integer"))
            .collect()
    };

    let hyphen = record(&psd, "Hyphen");
    let hyphen_words = words(hyphen);
    assert!(
        hyphen_words.contains("-\r"),
        "expected inserted hyphen before \\r, got {hyphen_words:?}"
    );
    let hyphen_data = engine_data(hyphen);
    assert!(
        hyphen_data.contains("/AutoHyphenate false"),
        "{hyphen_data}"
    );
    assert!(
        !hyphen_data.contains("/AutoHyphenate true"),
        "{hyphen_data}"
    );
    let hyphen_utf16 = hyphen_words.encode_utf16().count() as i32 + 1;
    let hyphen_para = parse_runs(&hyphen_data, 1);
    let hyphen_style = parse_runs(&hyphen_data, 2);
    assert_eq!(hyphen_para.len(), hyphen_words.split('\r').count());
    assert_eq!(hyphen_para.iter().sum::<i32>(), hyphen_utf16);
    assert_eq!(hyphen_style.iter().sum::<i32>(), hyphen_utf16);
    let hyphen_size: f64 = hyphen_data
        .split("/FontSize ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|num| num.parse().ok())
        .expect("font size");
    let hyphen_leading: f64 = hyphen_data
        .split("/Leading ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|num| num.parse().ok())
        .expect("leading");
    assert!(
        (hyphen_leading - hyphen_size * 1.6).abs() < 1e-2,
        "size={hyphen_size} leading={hyphen_leading}"
    );
    // Vertical centering places transform ty near the middle of the 40..260 box,
    // well below y=40.0.
    let hyphen_transform = type_transform(hyphen);
    assert!(
        hyphen_transform[5] > 70.0,
        "expected vertically centered ty > 70, got {}",
        hyphen_transform[5]
    );

    let wrapped = record(&psd, "Wrapped");
    let wrapped_words = words(wrapped);
    assert!(
        wrapped_words.contains('\r'),
        "expected explicit \\r breaks in {wrapped_words:?}"
    );
    let wrapped_data = engine_data(wrapped);
    assert!(
        wrapped_data.contains("/AutoHyphenate false"),
        "{wrapped_data}"
    );
    let wrapped_utf16 = wrapped_words.encode_utf16().count() as i32 + 1;
    assert_eq!(
        parse_runs(&wrapped_data, 1).iter().sum::<i32>(),
        wrapped_utf16
    );
    assert_eq!(
        parse_runs(&wrapped_data, 2).iter().sum::<i32>(),
        wrapped_utf16
    );
}
