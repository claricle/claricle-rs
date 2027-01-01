//! End-to-end tests for the claricle MCP server: the dispatch functions
//! driving real hub conversions and conformance runs, and the
//! `claricle-mcp` binary exchanging a full JSON-RPC session over stdio.

use std::io::Write;
use std::process::{Command, Stdio};

use claricle_mcp::base64;
use claricle_mcp::server::{handle_line, handle_message};
use claricle_mcp::tools::call_tool;
use serde_json::{json, Value};

/// A faithful 16x16 SVG: one filled rectangle, no device-space fields and
/// no content the rasterizer does not model.
const SIMPLE_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\">\
<rect width=\"16\" height=\"16\" fill=\"#000000\"/></svg>";

/// An SVG whose text content the rasterizer does not model: `svg -> png`
/// fails loudly as a projection error.
const SVG_WITH_TEXT: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\">\
<text x=\"1\" y=\"10\">hi</text></svg>";

/// A faithful PostScript page: a filled rectangle, no `%%LanguageLevel`
/// header (the lens defaults to Level 3).
const SIMPLE_PS: &[u8] = b"%!PS-Adobe-3.0\n%%BoundingBox: 0 0 100 100\n0 0 moveto 10 10 lineto 10 0 lineto closepath fill\nshowpage\n";

/// PostScript using the Level 3 `shfill` operator.
const LEVEL3_PS: &[u8] = b"%!PS-Adobe-3.0\n0 0 moveto shfill\n";

/// One standard WMF record: a 32-bit word count (including the 6-byte
/// header), the record function and the payload.
fn wmf_record(function: u16, body: &[u8]) -> Vec<u8> {
    let size_words = u16::try_from((6 + body.len()) / 2).expect("record size fits a word count");
    let mut out = u32::from(size_words).to_le_bytes().to_vec();
    out.extend_from_slice(&function.to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A standard WMF drawing one red-filled 60x40 rectangle without a stroke.
fn wmf_rect_fixture() -> Vec<u8> {
    let records = [
        // CreateBrushIndirect: BS_SOLID red (COLORREF 0x000000FF), hatch 0.
        wmf_record(0x02FC, &[0, 0, 0xFF, 0, 0, 0, 0, 0]),
        wmf_record(0x012D, &[0, 0]),       // SelectObject: object 0
        wmf_record(0x012D, &[0x08, 0x80]), // SelectObject: NULL_PEN
        // Rectangle: bottom 40, right 60, top 0, left 0.
        wmf_record(0x041B, &[40, 0, 60, 0, 0, 0, 0, 0]),
        wmf_record(0x0000, &[]), // EOF
    ];
    let body_len: usize = records.iter().map(Vec::len).sum();
    let total_bytes = 18 + body_len;
    let mut wmf = Vec::with_capacity(total_bytes);
    wmf.extend_from_slice(&1u16.to_le_bytes()); // memory metafile
    wmf.extend_from_slice(&9u16.to_le_bytes()); // header size in words
    wmf.extend_from_slice(&0x0300u16.to_le_bytes()); // version
    wmf.extend_from_slice(&u32::try_from(total_bytes / 2).unwrap().to_le_bytes());
    wmf.extend_from_slice(&1u16.to_le_bytes()); // object table entries
    wmf.extend_from_slice(&7u32.to_le_bytes()); // largest record in words
    wmf.extend_from_slice(&0u16.to_le_bytes()); // parameters
    for record in &records {
        wmf.extend_from_slice(record);
    }
    wmf
}

/// The smallest PDF document the eikogram-pdf writer serializes: a catalog,
/// a pages node and an empty page (the claricle conform test fixture).
fn plain_pdf() -> Vec<u8> {
    use eikogram_pdf::model::{Document, Object, Value};

    let mut document = Document {
        version: Some("1.7".to_string()),
        ..Document::default()
    };
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Catalog")),
            (Value::name(b"Pages"), Value::Reference { oid: 2, gen: 0 }),
        ]),
        1,
        0,
    ));
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Pages")),
            (
                Value::name(b"Kids"),
                Value::Array(vec![Value::Reference { oid: 3, gen: 0 }]),
            ),
            (Value::name(b"Count"), Value::Integer(1)),
        ]),
        2,
        0,
    ));
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Page")),
            (Value::name(b"Parent"), Value::Reference { oid: 2, gen: 0 }),
            (
                Value::name(b"MediaBox"),
                Value::Array(vec![
                    Value::Integer(0),
                    Value::Integer(0),
                    Value::Integer(612),
                    Value::Integer(792),
                ]),
            ),
            (Value::name(b"Resources"), Value::Dictionary(vec![])),
        ]),
        3,
        0,
    ));
    document.trailer = Some(Value::Dictionary(vec![(
        Value::name(b"Root"),
        Value::Reference { oid: 1, gen: 0 },
    )]));
    eikogram_pdf::to_bytes(&document)
}

/// A two-page PDF built through the eikogram-pdf document model and writer:
/// page 0 draws a red rectangle at the lower left of a 100x100 page, page 1
/// a blue rectangle at the upper right.
fn two_page_pdf() -> Vec<u8> {
    use eikogram_pdf::model::{Document, Object, Value};

    fn page(oid: i64, contents: i64) -> Object {
        Object::indirect(
            Value::Dictionary(vec![
                (Value::name(b"Type"), Value::name(b"Page")),
                (Value::name(b"Parent"), Value::Reference { oid: 2, gen: 0 }),
                (
                    Value::name(b"MediaBox"),
                    Value::Array(vec![
                        Value::Integer(0),
                        Value::Integer(0),
                        Value::Integer(100),
                        Value::Integer(100),
                    ]),
                ),
                (Value::name(b"Resources"), Value::Dictionary(vec![])),
                (
                    Value::name(b"Contents"),
                    Value::Reference {
                        oid: contents,
                        gen: 0,
                    },
                ),
            ]),
            oid,
            0,
        )
    }

    fn content(oid: i64, bytes: &[u8]) -> Object {
        Object::indirect(
            Value::Stream {
                dict: vec![],
                bytes: bytes.to_vec(),
            },
            oid,
            0,
        )
    }

    let mut document = Document {
        version: Some("1.7".to_string()),
        ..Document::default()
    };
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Catalog")),
            (Value::name(b"Pages"), Value::Reference { oid: 2, gen: 0 }),
        ]),
        1,
        0,
    ));
    document.insert(Object::indirect(
        Value::Dictionary(vec![
            (Value::name(b"Type"), Value::name(b"Pages")),
            (
                Value::name(b"Kids"),
                Value::Array(vec![
                    Value::Reference { oid: 3, gen: 0 },
                    Value::Reference { oid: 4, gen: 0 },
                ]),
            ),
            (Value::name(b"Count"), Value::Integer(2)),
        ]),
        2,
        0,
    ));
    document.insert(page(3, 5));
    document.insert(page(4, 6));
    document.insert(content(
        5,
        b"1 0 0 rg\n10 10 m 40 10 l 40 40 l 10 40 l h f\n",
    ));
    document.insert(content(
        6,
        b"0 0 1 rg\n60 60 m 90 60 l 90 90 l 60 90 l h f\n",
    ));
    document.trailer = Some(Value::Dictionary(vec![(
        Value::name(b"Root"),
        Value::Reference { oid: 1, gen: 0 },
    )]));
    eikogram_pdf::writer::write(&document).expect("the two-page PDF fixture writes")
}

fn request(id: Value, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

/// Sends a `tools/call` request through the dispatch function and returns
/// the JSON-RPC response, asserting it carries no protocol-level error.
fn tool_call_result(name: &str, arguments: Value) -> Value {
    let response = handle_message(&request(
        json!(1),
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    ))
    .expect("tools/call is a request");
    assert!(
        response.get("error").is_none(),
        "unexpected JSON-RPC error: {response}"
    );
    assert_eq!(response["jsonrpc"], "2.0");
    assert_eq!(response["id"], 1);
    response["result"].clone()
}

/// Asserts the tool result is an `isError: true` structured failure and
/// returns its structured error body.
fn tool_error(result: &Value) -> &Value {
    assert_eq!(result["isError"], true, "expected isError: {result}");
    let body = &result["structuredContent"];
    assert!(body["kind"].is_string(), "missing kind: {body}");
    assert!(body["class"].is_string(), "missing class: {body}");
    assert!(
        body["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty()),
        "missing message: {body}"
    );
    // The text content mirrors the structured error body.
    let text = result["content"][0]["text"]
        .as_str()
        .expect("text content is a string");
    let parsed: Value = serde_json::from_str(text).expect("text content is JSON");
    assert_eq!(&parsed, body);
    body
}

#[test]
fn dispatch_initialize_lists_tools_and_pings() {
    let response = handle_message(&request(
        json!(1),
        "initialize",
        json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "claricle-mcp-test", "version": "1.0" }
        }),
    ))
    .expect("initialize is a request");
    assert_eq!(response["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(response["result"]["serverInfo"]["name"], "claricle-mcp");
    assert_eq!(
        response["result"]["capabilities"]["tools"]["listChanged"],
        false
    );

    // notifications/initialized is a notification: no response.
    assert!(handle_message(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    }))
    .is_none());

    let response =
        handle_message(&request(json!(2), "ping", json!({}))).expect("ping is a request");
    assert_eq!(response["result"], json!({}));

    let response = handle_message(&request(json!(3), "tools/list", json!({})))
        .expect("tools/list is a request");
    let tools = response["result"]["tools"]
        .as_array()
        .expect("tools is an array");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool names are strings"))
        .collect();
    assert_eq!(
        names,
        [
            "claricle_formats",
            "claricle_supports",
            "claricle_convert",
            "claricle_conform",
            "claricle_repair"
        ]
    );
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert!(tool["description"].is_string());
    }
    let convert = &tools[2];
    assert_eq!(
        convert["inputSchema"]["required"],
        json!(["bytes_base64", "from", "to"])
    );
    assert_eq!(
        convert["inputSchema"]["properties"]["page"]["type"],
        "integer"
    );
    assert_eq!(convert["inputSchema"]["properties"]["page"]["minimum"], 0);
    assert!(convert["description"]
        .as_str()
        .is_some_and(|description| description.contains("page")));
}

#[test]
fn claricle_formats_lists_formats_and_the_supports_matrix() {
    let result = tool_call_result("claricle_formats", json!({}));
    assert_eq!(result["isError"], false);
    let body = &result["structuredContent"];
    let formats = body["formats"].as_array().expect("formats is an array");
    let names: Vec<&str> = formats
        .iter()
        .map(|format| format["name"].as_str().expect("format names are strings"))
        .collect();
    assert_eq!(
        names,
        [
            "svg", "emf", "cgm", "pdf", "ps", "wmf", "png", "dib", "jpeg", "webp", "tiff", "gif",
            "bmp", "avif", "jxl", "heic", "psd", "pnm", "tga", "qoi", "dds", "qr"
        ]
    );
    let matrix = &body["conversion_matrix"];
    assert_eq!(matrix["svg"]["emf"], true);
    assert_eq!(matrix["svg"]["png"], true);
    assert_eq!(matrix["png"]["dib"], true);
    assert_eq!(matrix["qr"]["svg"], true);
    assert_eq!(matrix["svg"]["svg"], false);
    assert_eq!(matrix["png"]["svg"], true);
    assert_eq!(matrix["dib"]["pdf"], true);
    assert_eq!(matrix["wmf"]["svg"], true);
    assert_eq!(matrix["wmf"]["png"], true);
    assert_eq!(matrix["svg"]["wmf"], true);
    assert_eq!(matrix["qr"]["wmf"], true);
    assert_eq!(matrix["png"]["jpeg"], true);
    assert_eq!(matrix["jpeg"]["png"], true);
    assert_eq!(matrix["svg"]["bmp"], true);
    assert_eq!(matrix["webp"]["tiff"], true);
    assert_eq!(matrix["gif"]["qr"], true);
    assert_eq!(matrix["qr"]["jpeg"], true);
    assert_eq!(matrix["jpeg"]["jpeg"], false);
    assert_eq!(matrix["jpeg"]["wmf"], true);
    assert_eq!(matrix["bmp"]["wmf"], true);
    assert_eq!(matrix["png"]["avif"], true);
    assert_eq!(matrix["avif"]["png"], true);
    assert_eq!(matrix["svg"]["jxl"], true);
    assert_eq!(matrix["jxl"]["heic"], true);
    assert_eq!(matrix["heic"]["qr"], true);
    assert_eq!(matrix["qr"]["avif"], true);
    assert_eq!(matrix["avif"]["avif"], false);
    assert_eq!(matrix["jxl"]["wmf"], true);
    assert_eq!(matrix["heic"]["wmf"], true);
    assert_eq!(matrix["psd"]["png"], true);
    assert_eq!(matrix["png"]["psd"], true);
    assert_eq!(matrix["psd"]["svg"], true);
    assert_eq!(matrix["svg"]["psd"], true);
    assert_eq!(matrix["psd"]["qr"], true);
    assert_eq!(matrix["qr"]["psd"], true);
    assert_eq!(matrix["psd"]["psd"], false);
    assert_eq!(matrix["psd"]["wmf"], true);
    assert_eq!(matrix["wmf"]["psd"], true);
    assert_eq!(matrix["wmf"]["wmf"], false);
    assert_eq!(matrix["pnm"]["png"], true);
    assert_eq!(matrix["png"]["tga"], true);
    assert_eq!(matrix["qoi"]["dds"], true);
    assert_eq!(matrix["svg"]["pnm"], true);
    assert_eq!(matrix["tga"]["qr"], true);
    assert_eq!(matrix["qr"]["qoi"], true);
    assert_eq!(matrix["dds"]["dds"], false);
    let jpeg = formats
        .iter()
        .find(|format| format["name"] == "jpeg")
        .expect("jpeg is listed");
    assert_eq!(jpeg["kind"], "raster");
    assert_eq!(jpeg["conform_lens"], false);
    let png = formats
        .iter()
        .find(|format| format["name"] == "png")
        .expect("png is listed");
    assert_eq!(png["kind"], "raster");
    assert_eq!(png["conform_lens"], true);
    for name in ["avif", "jxl", "heic", "psd", "pnm", "tga", "qoi", "dds"] {
        let format = formats
            .iter()
            .find(|format| format["name"] == name)
            .unwrap_or_else(|| panic!("{name} is listed"));
        assert_eq!(format["kind"], "raster", "{name} kind");
        assert_eq!(format["conform_lens"], false, "{name} conform_lens");
    }
}

#[test]
fn claricle_supports_reports_pairs_and_rejects_unknown_formats() {
    let result = tool_call_result("claricle_supports", json!({"from": "svg", "to": "emf"}));
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "png", "to": "svg"}));
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "svg", "to": "svg"}));
    assert_eq!(result["structuredContent"]["supported"], false);

    let result = tool_call_result("claricle_supports", json!({"from": " SVG ", "to": "PNG"}));
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "svg", "to": "webpx"}));
    let error = tool_error(&result);
    assert_eq!(error["kind"], "invalid_format");
    assert_eq!(error["class"], "ArgumentError");
    assert_eq!(error["input"], "webpx");

    let result = tool_call_result("claricle_supports", json!({"from": "svg", "to": "heic"}));
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "avif", "to": "avif"}));
    assert_eq!(result["structuredContent"]["supported"], false);

    let result = tool_call_result("claricle_supports", json!({"from": "png", "to": "jpeg"}));
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "jpeg", "to": "svg"}));
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "bmp", "to": "bmp"}));
    assert_eq!(result["structuredContent"]["supported"], false);

    let result = tool_call_result("claricle_supports", json!({"from": "wmf", "to": "png"}));
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "svg", "to": "wmf"}));
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "wmf", "to": "wmf"}));
    assert_eq!(result["structuredContent"]["supported"], false);

    let result = tool_call_result("claricle_supports", json!({"from": "psd", "to": "png"}));
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "svg", "to": "psd"}));
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "psd", "to": "psd"}));
    assert_eq!(result["structuredContent"]["supported"], false);

    let result = tool_call_result("claricle_supports", json!({"from": "psd", "to": "wmf"}));
    assert_eq!(result["structuredContent"]["supported"], true);

    let result = tool_call_result("claricle_supports", json!({"from": "pnm", "to": "tga"}));
    assert_eq!(result["structuredContent"]["supported"], true);
}

#[test]
fn claricle_convert_svg_to_emf_returns_real_emf_bytes_and_a_faithful_loss() {
    let result = tool_call_result(
        "claricle_convert",
        json!({
            "bytes_base64": base64::encode(SIMPLE_SVG.as_bytes()),
            "from": "svg",
            "to": "emf"
        }),
    );
    assert_eq!(result["isError"], false);
    let body = &result["structuredContent"];
    let encoded = body["bytes_base64"]
        .as_str()
        .expect("bytes_base64 is a string");
    let bytes = base64::decode(encoded).expect("converted bytes are base64");
    assert!(bytes.len() > 44, "EMF output is too short: {}", bytes.len());
    assert_eq!(&bytes[..4], &[0x01, 0x00, 0x00, 0x00]);
    assert_eq!(&bytes[40..44], b" EMF");
    assert_eq!(body["loss"], json!({"faithful": true, "entries": []}));

    // The text content mirrors the structured content.
    let text = result["content"][0]["text"]
        .as_str()
        .expect("text content is a string");
    let parsed: Value = serde_json::from_str(text).expect("text content is JSON");
    assert_eq!(&parsed, body);
}

#[test]
fn claricle_convert_reports_loud_losses_and_maps_hub_errors() {
    // SVG -> PDF records omitted device paint: a loud, populated report.
    let result = tool_call_result(
        "claricle_convert",
        json!({
            "bytes_base64": base64::encode(SIMPLE_SVG.as_bytes()),
            "from": "svg",
            "to": "pdf"
        }),
    );
    assert_eq!(result["isError"], false);
    let body = &result["structuredContent"];
    let pdf = base64::decode(
        body["bytes_base64"]
            .as_str()
            .expect("bytes_base64 is a string"),
    )
    .expect("PDF output is base64");
    assert!(pdf.starts_with(b"%PDF-"), "not a PDF");
    assert_eq!(body["loss"]["faithful"], false);
    let entries = body["loss"]["entries"]
        .as_array()
        .expect("loss entries is an array");
    assert!(!entries.is_empty());
    assert!(entries
        .iter()
        .any(|entry| entry["code"] == "run-device-paint"
            && entry["detail"]
                .as_str()
                .is_some_and(|detail| !detail.is_empty())));
    for entry in entries {
        assert!(entry["code"].is_string());
        assert!(entry["detail"].is_string());
    }

    // Projection failure: text the rasterizer does not model.
    let result = tool_call_result(
        "claricle_convert",
        json!({
            "bytes_base64": base64::encode(SVG_WITH_TEXT.as_bytes()),
            "from": "svg",
            "to": "png"
        }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "projection");
    assert_eq!(error["class"], "ProjectionError");
    assert_eq!(error["loss"]["faithful"], false);
    assert!(!error["loss"]["entries"]
        .as_array()
        .expect("loss entries is an array")
        .is_empty());

    // Unsupported: same-format pair.
    let result = tool_call_result(
        "claricle_convert",
        json!({
            "bytes_base64": base64::encode(SIMPLE_SVG.as_bytes()),
            "from": "svg",
            "to": "svg"
        }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "unsupported");
    assert_eq!(error["class"], "UnsupportedConversion");
    assert_eq!(error["from"], "svg");
    assert_eq!(error["to"], "svg");

    // Decode: bytes that are not a PNG.
    let result = tool_call_result(
        "claricle_convert",
        json!({
            "bytes_base64": base64::encode(b"not a png at all"),
            "from": "png",
            "to": "dib"
        }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "decode");
    assert_eq!(error["class"], "DecodeError");
    assert_eq!(error["format"], "png");
    assert!(error["detail"].is_string());
}

#[test]
fn claricle_convert_selects_a_pdf_page() {
    let pdf = two_page_pdf();
    let encoded = base64::encode(&pdf);

    // Omitting `page` converts the first page exactly as the hub's default
    // conversion does.
    let omitted = tool_call_result(
        "claricle_convert",
        json!({ "bytes_base64": encoded, "from": "pdf", "to": "svg" }),
    );
    assert_eq!(omitted["isError"], false);
    let default_bytes = base64::decode(
        omitted["structuredContent"]["bytes_base64"]
            .as_str()
            .expect("bytes_base64 is a string"),
    )
    .expect("converted SVG is base64");
    assert_eq!(
        default_bytes,
        claricle::convert(&pdf, claricle::Format::Pdf, claricle::Format::Svg)
            .expect("the hub converts pdf -> svg")
            .0
    );

    // `page: 0` and `page: null` select the same first page.
    for page in [json!(0), json!(null)] {
        let result = tool_call_result(
            "claricle_convert",
            json!({
                "bytes_base64": encoded,
                "from": "pdf",
                "to": "svg",
                "page": page
            }),
        );
        assert_eq!(result["isError"], false, "page {page}: {result}");
        let bytes = base64::decode(
            result["structuredContent"]["bytes_base64"]
                .as_str()
                .expect("bytes_base64 is a string"),
        )
        .expect("converted SVG is base64");
        assert_eq!(
            bytes, default_bytes,
            "page {page} matches the default conversion"
        );
    }

    // Page 1 selects the second page's drawing: different content.
    let result = tool_call_result(
        "claricle_convert",
        json!({ "bytes_base64": encoded, "from": "pdf", "to": "svg", "page": 1 }),
    );
    assert_eq!(result["isError"], false);
    let page1 = base64::decode(
        result["structuredContent"]["bytes_base64"]
            .as_str()
            .expect("bytes_base64 is a string"),
    )
    .expect("converted SVG is base64");
    assert_ne!(page1, default_bytes, "page 1 must differ from page 0");
    let page0_text = std::str::from_utf8(&default_bytes).expect("SVG is UTF-8");
    let page1_text = std::str::from_utf8(&page1).expect("SVG is UTF-8");
    assert!(page0_text.contains("#FF0000"), "{page0_text}");
    assert!(!page0_text.contains("#0000FF"), "{page0_text}");
    assert!(page1_text.contains("#0000FF"), "{page1_text}");
    assert!(!page1_text.contains("#FF0000"), "{page1_text}");

    // PDF -> PNG page selection composes the raster lane.
    let page0_png = tool_call_result(
        "claricle_convert",
        json!({ "bytes_base64": encoded, "from": "pdf", "to": "png", "page": 0 }),
    );
    let page1_png = tool_call_result(
        "claricle_convert",
        json!({ "bytes_base64": encoded, "from": "pdf", "to": "png", "page": 1 }),
    );
    for result in [&page0_png, &page1_png] {
        assert_eq!(result["isError"], false);
        let bytes = base64::decode(
            result["structuredContent"]["bytes_base64"]
                .as_str()
                .expect("bytes_base64 is a string"),
        )
        .expect("converted PNG is base64");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "not PNG bytes");
    }
    assert_ne!(
        page0_png["structuredContent"]["bytes_base64"],
        page1_png["structuredContent"]["bytes_base64"]
    );

    // Out-of-range page: loud projection error, no output bytes.
    let result = tool_call_result(
        "claricle_convert",
        json!({ "bytes_base64": encoded, "from": "pdf", "to": "svg", "page": 2 }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "projection");
    assert_eq!(error["class"], "ProjectionError");
    assert!(error.get("bytes_base64").is_none());
    let entries = error["loss"]["entries"]
        .as_array()
        .expect("loss entries is an array");
    assert_eq!(entries.len(), 1, "{error}");
    assert_eq!(entries[0]["code"], "page-out-of-range");
    let detail = entries[0]["detail"].as_str().expect("detail is a string");
    assert!(detail.contains("page 2"), "{detail}");
    assert!(detail.contains("2 page(s)"), "{detail}");

    // Non-PDF page 0 is the default conversion; page > 0 is a loud
    // page-selection-unsupported projection error.
    let svg_b64 = base64::encode(SIMPLE_SVG.as_bytes());
    let default_emf = tool_call_result(
        "claricle_convert",
        json!({ "bytes_base64": svg_b64, "from": "svg", "to": "emf" }),
    );
    let page_zero = tool_call_result(
        "claricle_convert",
        json!({ "bytes_base64": svg_b64, "from": "svg", "to": "emf", "page": 0 }),
    );
    assert_eq!(
        page_zero["structuredContent"], default_emf["structuredContent"],
        "non-PDF page 0 equals the default conversion"
    );
    let result = tool_call_result(
        "claricle_convert",
        json!({ "bytes_base64": svg_b64, "from": "svg", "to": "emf", "page": 1 }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "projection");
    assert_eq!(error["class"], "ProjectionError");
    let entries = error["loss"]["entries"]
        .as_array()
        .expect("loss entries is an array");
    assert_eq!(entries.len(), 1, "{error}");
    assert_eq!(entries[0]["code"], "page-selection-unsupported");
    assert!(
        entries[0]["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("svg")),
        "{error}"
    );
}

#[test]
fn claricle_conform_on_a_small_pdf_returns_the_diagnostics_v1_report() {
    let pdf = plain_pdf();

    // Default profile: structural, valid and clean.
    let result = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(&pdf), "format": "pdf" }),
    );
    assert_eq!(result["isError"], false);
    let report = &result["structuredContent"];
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["profile"]["id"], "structural");
    assert_eq!(report["valid"], true);
    assert_eq!(report["diagnostics"], json!([]));

    // The pdfa4 profile flags the same document.
    let result = tool_call_result(
        "claricle_conform",
        json!({
            "bytes_base64": base64::encode(&pdf),
            "format": "pdf",
            "profile": "pdfa4"
        }),
    );
    assert_eq!(result["isError"], false);
    let report = &result["structuredContent"];
    assert_eq!(report["profile"]["id"], "pdf-a-4");
    assert_eq!(report["valid"], false);
    let diagnostics = report["diagnostics"]
        .as_array()
        .expect("diagnostics is an array");
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic["kind"] == "PDFA4-001"),
        "{diagnostics:?}"
    );

    // A format with no Rust conform lens.
    let result = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(b"anything"), "format": "wmf" }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "no_conform_lens");
    assert_eq!(error["class"], "NoConformLens");
    assert_eq!(error["format"], "wmf");

    // The SVG lens: the default secure-static profile validates a clean
    // document and flags a script element; the alias names the same profile.
    let clean_svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">\
<rect width=\"10\" height=\"10\"/></svg>";
    let result = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(clean_svg.as_bytes()), "format": "svg" }),
    );
    assert_eq!(result["isError"], false);
    let report = &result["structuredContent"];
    assert_eq!(report["producer"]["name"], "eikogram-svg");
    assert_eq!(report["profile"]["id"], "svg_2_secure_static");
    assert_eq!(report["valid"], true);
    assert_eq!(report["diagnostics"], json!([]));

    let scripted = "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
    let result = tool_call_result(
        "claricle_conform",
        json!({
            "bytes_base64": base64::encode(scripted.as_bytes()),
            "format": "svg",
            "profile": "svg-secure-static"
        }),
    );
    assert_eq!(result["isError"], false);
    let report = &result["structuredContent"];
    assert_eq!(report["profile"]["id"], "svg_2_secure_static");
    assert_eq!(report["valid"], false);
    assert_eq!(
        report["diagnostics"][0]["requirement_id"],
        "svg2.secure_static.script"
    );

    // An undefined profile for a lens-backed format.
    let result = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(&pdf), "format": "pdf", "profile": "bogus" }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "unknown_profile");
    assert_eq!(error["class"], "UnknownProfile");
    assert_eq!(error["format"], "pdf");
    assert_eq!(error["profile"], "bogus");

    // Unparseable bytes fail as a decode error.
    let result = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(b"not a pdf"), "format": "pdf" }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "decode");
    assert_eq!(error["class"], "DecodeError");
    assert_eq!(error["format"], "pdf");
}

/// A minimal valid EMF: an 88-byte EMR_HEADER and a 20-byte EMR_EOF.
fn minimal_emf_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    for value in [
        1u32,
        88,
        0,
        0,
        10,
        10,
        0,
        0,
        100,
        100,
        0x464D_4520,
        0x0001_0000,
        108,
        2,
    ] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    for value in [0u32, 0, 0, 10, 10, 3, 3] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    assert_eq!(out.len(), 88);
    for value in [14u32, 20, 0, 0, 20] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

#[test]
fn claricle_conform_on_an_emf_metafile_runs_the_hub_lens() {
    let emf = minimal_emf_bytes();
    let result = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(&emf), "format": "emf" }),
    );
    assert_eq!(result["isError"], false);
    let report = &result["structuredContent"];
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["producer"]["name"], "claricle");
    assert_eq!(report["profile"]["id"], "emf");
    assert_eq!(report["valid"], true);
    assert_eq!(report["diagnostics"], json!([]));

    // The tolerant profile downgrades a drifted record count to a warning.
    let mut drifted = emf.clone();
    drifted[52..56].copy_from_slice(&99u32.to_le_bytes());
    let strict = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(&drifted), "format": "emf" }),
    );
    assert_eq!(strict["isError"], false);
    assert_eq!(strict["structuredContent"]["valid"], false);
    assert_eq!(
        strict["structuredContent"]["diagnostics"][0]["requirement_id"],
        "emf.header.records-count"
    );
    let tolerant = tool_call_result(
        "claricle_conform",
        json!({
            "bytes_base64": base64::encode(&drifted),
            "format": "emf",
            "profile": "emf-tolerant"
        }),
    );
    assert_eq!(tolerant["isError"], false);
    let report = &tolerant["structuredContent"];
    assert_eq!(report["profile"]["id"], "emf-tolerant");
    assert_eq!(report["valid"], true);
    assert_eq!(
        report["diagnostics"][0]["requirement_id"],
        "emf.header.records-count"
    );
    assert_eq!(report["diagnostics"][0]["severity"], "warning");
    assert!(report["diagnostics"][0]["context"]["waiver"].is_string());
}

#[test]
fn claricle_convert_wmf_and_conform_postscript() {
    // WMF plays into the drawing model as a source and the hub's WMF writer
    // targets it from every other format; only wmf -> wmf is unsupported.
    let wmf = wmf_rect_fixture();
    let result = tool_call_result(
        "claricle_convert",
        json!({
            "bytes_base64": base64::encode(&wmf),
            "from": "wmf",
            "to": "svg"
        }),
    );
    assert_eq!(result["isError"], false);
    let body = &result["structuredContent"];
    let svg = base64::decode(
        body["bytes_base64"]
            .as_str()
            .expect("bytes_base64 is a string"),
    )
    .expect("SVG output is base64");
    assert!(std::str::from_utf8(&svg)
        .expect("SVG output is UTF-8")
        .contains("<svg"));
    assert_eq!(body["loss"], json!({"faithful": true, "entries": []}));

    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\">\
<rect width=\"16\" height=\"16\" fill=\"#ff0000\"/></svg>";
    let result = tool_call_result(
        "claricle_convert",
        json!({
            "bytes_base64": base64::encode(svg.as_bytes()),
            "from": "svg",
            "to": "wmf"
        }),
    );
    assert_eq!(result["isError"], false, "{result}");
    let out = base64::decode(
        result["structuredContent"]["bytes_base64"]
            .as_str()
            .expect("bytes_base64 is a string"),
    )
    .expect("WMF output is base64");
    assert_eq!(&out[..4], &[0xD7, 0xCD, 0xC6, 0x9A], "placeable WMF key");
    assert!(result["structuredContent"]["loss"]["faithful"].is_boolean());

    // wmf -> wmf stays unsupported.
    let result = tool_call_result(
        "claricle_convert",
        json!({
            "bytes_base64": base64::encode(&wmf),
            "from": "wmf",
            "to": "wmf"
        }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "unsupported");
    assert_eq!(error["from"], "wmf");
    assert_eq!(error["to"], "wmf");

    // PostScript conform lens: default level from the document header.
    let result = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(SIMPLE_PS), "format": "ps" }),
    );
    assert_eq!(result["isError"], false);
    let report = &result["structuredContent"];
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["producer"]["name"], "eikogram-ps");
    assert_eq!(report["profile"]["id"], "postscript-level-3");
    assert_eq!(report["valid"], true);
    assert_eq!(report["diagnostics"], json!([]));

    // A named profile pins the target language level: shfill is Level 3.
    let result = tool_call_result(
        "claricle_conform",
        json!({
            "bytes_base64": base64::encode(LEVEL3_PS),
            "format": "ps",
            "profile": "postscript-level-1"
        }),
    );
    assert_eq!(result["isError"], false);
    let report = &result["structuredContent"];
    assert_eq!(report["profile"]["id"], "postscript-level-1");
    assert_eq!(report["valid"], false);
    let diagnostics = report["diagnostics"]
        .as_array()
        .expect("diagnostics is an array");
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic["kind"] == "level"
            && diagnostic["requirement_id"] == "postscript.level.operator-available"
    }));

    // Grammar failures are report findings, not tool errors.
    let result = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(b")"), "format": "ps" }),
    );
    assert_eq!(result["isError"], false);
    let report = &result["structuredContent"];
    assert_eq!(report["valid"], false);
    assert_eq!(report["diagnostics"][0]["kind"], "grammar");
    assert_eq!(
        report["diagnostics"][0]["requirement_id"],
        "postscript.grammar.syntax"
    );

    let result = tool_call_result(
        "claricle_conform",
        json!({
            "bytes_base64": base64::encode(SIMPLE_PS),
            "format": "ps",
            "profile": "postscript-level-4"
        }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "unknown_profile");
    assert_eq!(error["class"], "UnknownProfile");
    assert_eq!(error["format"], "ps");
    assert_eq!(error["profile"], "postscript-level-4");
}

#[test]
fn claricle_repair_fixes_namespace_illegal_characters_and_viewbox() {
    let input = "<svg width=\"64\" height=\"64\"><text>a\u{0001}b</text></svg>";
    let result = tool_call_result(
        "claricle_repair",
        json!({
            "bytes_base64": base64::encode(input.as_bytes()),
            "format": "svg"
        }),
    );
    assert_eq!(result["isError"], false);
    let body = &result["structuredContent"];
    assert_eq!(body["changed"], true);
    let fixes = body["fixes"].as_array().expect("fixes is an array");
    let codes: Vec<&str> = fixes
        .iter()
        .map(|fix| fix["code"].as_str().expect("fix code is a string"))
        .collect();
    assert_eq!(
        codes,
        [
            "svg.illegal_character_removed",
            "svg.namespace_declaration_added",
            "viewbox_generation"
        ]
    );
    assert_eq!(
        fixes[0]["message"],
        "Removed 1 character(s) not permitted by XML 1.0"
    );
    assert_eq!(fixes[0]["details"]["count"], 1);
    assert_eq!(fixes[0]["details"]["codepoints"], json!(["U+0001"]));
    assert_eq!(fixes[1]["details"]["attribute"], "xmlns");
    assert_eq!(fixes[1]["details"]["value"], "http://www.w3.org/2000/svg");
    assert_eq!(fixes[2]["details"]["remediation"], "ViewboxRemediation");
    let bytes = base64::decode(
        body["bytes_base64"]
            .as_str()
            .expect("bytes_base64 is a string"),
    )
    .expect("repaired bytes are base64");
    let output = String::from_utf8(bytes).expect("repaired SVG is UTF-8");
    assert!(
        output.contains("xmlns=\"http://www.w3.org/2000/svg\""),
        "{output}"
    );
    assert!(output.contains("viewBox=\"0 0 64 64\""), "{output}");
    assert!(output.contains("<text>ab</text>"), "{output}");
    assert!(!output.contains('\u{0001}'), "{output}");

    // The text content mirrors the structured content.
    let text = result["content"][0]["text"]
        .as_str()
        .expect("text content is a string");
    let parsed: Value = serde_json::from_str(text).expect("text content is JSON");
    assert_eq!(&parsed, body);
}

#[test]
fn claricle_repair_noop_returns_the_input_bytes_verbatim() {
    let input = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\" \
viewBox=\"0 0 16 16\"><rect width=\"16\" height=\"16\"/></svg>";
    let result = tool_call_result(
        "claricle_repair",
        json!({
            "bytes_base64": base64::encode(input.as_bytes()),
            "format": "svg"
        }),
    );
    assert_eq!(result["isError"], false);
    let body = &result["structuredContent"];
    assert_eq!(body["changed"], false);
    assert_eq!(body["fixes"], json!([]));
    let bytes = base64::decode(
        body["bytes_base64"]
            .as_str()
            .expect("bytes_base64 is a string"),
    )
    .expect("repaired bytes are base64");
    assert_eq!(bytes, input.as_bytes());
}

#[test]
fn claricle_repair_malformed_svg_maps_to_decode_error() {
    let result = tool_call_result(
        "claricle_repair",
        json!({
            "bytes_base64": base64::encode(b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect></svg>"),
            "format": "svg"
        }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "decode");
    assert_eq!(error["class"], "DecodeError");
    assert_eq!(error["format"], "svg");
    assert!(error["detail"].is_string());
}

#[test]
fn claricle_repair_non_svg_maps_to_no_repair_error() {
    let result = tool_call_result(
        "claricle_repair",
        json!({
            "bytes_base64": base64::encode(&plain_pdf()),
            "format": "pdf"
        }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "no_repair");
    assert_eq!(error["class"], "NoRepair");
    assert_eq!(error["format"], "pdf");
    assert!(error["message"]
        .as_str()
        .expect("message is a string")
        .contains("not supported for repair"));

    // Unknown format names and invalid base64 keep the existing argument
    // error mapping.
    let result = tool_call_result(
        "claricle_repair",
        json!({ "bytes_base64": base64::encode(b"<svg/>"), "format": "webpx" }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "invalid_format");
    assert_eq!(error["class"], "ArgumentError");
    assert_eq!(error["input"], "webpx");

    let result = tool_call_result(
        "claricle_repair",
        json!({ "bytes_base64": "not base64!!!", "format": "svg" }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "invalid_base64");
    assert_eq!(error["class"], "ArgumentError");
}

#[test]
fn invalid_arguments_and_protocol_errors_are_reported_without_panicking() {
    // Malformed base64 is a structured tool error.
    let result = tool_call_result(
        "claricle_convert",
        json!({ "bytes_base64": "not base64!!!", "from": "svg", "to": "emf" }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "invalid_base64");
    assert_eq!(error["class"], "ArgumentError");

    // Unknown tool: JSON-RPC -32602.
    let response = handle_message(&request(
        json!(1),
        "tools/call",
        json!({ "name": "claricle_nope", "arguments": {} }),
    ))
    .expect("tools/call is a request");
    assert_eq!(response["error"]["code"], -32602);
    assert_eq!(response["error"]["message"], "Unknown tool: claricle_nope");

    // Invalid params: missing required argument.
    let response = handle_message(&request(
        json!(2),
        "tools/call",
        json!({ "name": "claricle_convert", "arguments": { "from": "svg", "to": "emf" } }),
    ))
    .expect("tools/call is a request");
    assert_eq!(response["error"]["code"], -32602);

    // Invalid params: wrong argument type and unknown argument.
    let response = handle_message(&request(
        json!(3),
        "tools/call",
        json!({ "name": "claricle_supports", "arguments": { "from": 1, "to": "emf" } }),
    ))
    .expect("tools/call is a request");
    assert_eq!(response["error"]["code"], -32602);
    let response = handle_message(&request(
        json!(4),
        "tools/call",
        json!({ "name": "claricle_supports", "arguments": { "from": "svg", "to": "emf", "x": 1 } }),
    ))
    .expect("tools/call is a request");
    assert_eq!(response["error"]["code"], -32602);

    // Invalid params: the optional convert `page` must be a non-negative
    // integer.
    for bad_page in [json!(-1), json!(1.5), json!("1")] {
        let response = handle_message(&request(
            json!(50),
            "tools/call",
            json!({
                "name": "claricle_convert",
                "arguments": {
                    "bytes_base64": "AA==",
                    "from": "pdf",
                    "to": "svg",
                    "page": bad_page
                }
            }),
        ))
        .expect("tools/call is a request");
        assert_eq!(response["error"]["code"], -32602, "page = {bad_page}");
    }

    // Invalid params: arguments is not an object.
    let response = handle_message(&request(
        json!(5),
        "tools/call",
        json!({ "name": "claricle_formats", "arguments": "no" }),
    ))
    .expect("tools/call is a request");
    assert_eq!(response["error"]["code"], -32602);

    // Unknown method: -32601.
    let response = handle_message(&request(json!(6), "sampling/createMessage", json!({})))
        .expect("unknown method is a request");
    assert_eq!(response["error"]["code"], -32601);

    // Parse error: -32700, id null.
    let response = handle_line("{not json").expect("a parse error is answered");
    assert_eq!(response["error"]["code"], -32700);
    assert!(response["id"].is_null());

    // Blank lines and notifications produce no response.
    assert!(handle_line("  \t ").is_none());
    assert!(
        handle_line("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}").is_none()
    );

    // The dispatch functions still work after all of the above.
    let supported = call_tool("claricle_supports", &json!({"from": "svg", "to": "emf"}))
        .expect("supports succeeds");
    assert_eq!(supported["supported"], true);
}

#[test]
fn stdio_binary_exchanges_a_full_mcp_session() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_claricle-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("claricle-mcp binary starts");
    let svg_base64 = base64::encode(SIMPLE_SVG.as_bytes());
    let pdf_base64 = base64::encode(&plain_pdf());
    let session = [
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "claricle-mcp-test", "version": "0.1.0" }
            }
        }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "claricle_convert",
                "arguments": { "bytes_base64": svg_base64, "from": "svg", "to": "emf" }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "claricle_conform",
                "arguments": { "bytes_base64": pdf_base64, "format": "pdf" }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "claricle_formats", "arguments": {} }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "claricle_convert",
                "arguments": { "bytes_base64": "!!!", "from": "svg", "to": "emf" }
            }
        }),
    ];
    {
        let stdin = child.stdin.as_mut().expect("stdin is piped");
        for message in &session {
            writeln!(stdin, "{message}").expect("write request");
        }
        writeln!(stdin, "{{not json").expect("write malformed line");
        stdin.flush().expect("flush requests");
    }
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("claricle-mcp exits");
    assert!(
        output.status.success(),
        "server exited with {:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let responses: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).expect("each response line is JSON"))
        .collect();
    assert_eq!(responses.len(), 8, "responses: {stdout}");

    assert_eq!(responses[0]["id"], 1);
    assert_eq!(responses[0]["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "claricle-mcp");

    assert_eq!(responses[1]["id"], 2);
    assert_eq!(responses[1]["result"], json!({}));

    assert_eq!(responses[2]["id"], 3);
    assert_eq!(
        responses[2]["result"]["tools"]
            .as_array()
            .map(|tools| tools.len()),
        Some(5)
    );

    assert_eq!(responses[3]["id"], 4);
    assert_eq!(responses[3]["result"]["isError"], false);
    let body = &responses[3]["result"]["structuredContent"];
    let emf = base64::decode(
        body["bytes_base64"]
            .as_str()
            .expect("bytes_base64 is a string"),
    )
    .expect("EMF output is base64");
    assert_eq!(&emf[40..44], b" EMF");
    assert_eq!(body["loss"], json!({"faithful": true, "entries": []}));

    assert_eq!(responses[4]["id"], 5);
    assert_eq!(responses[4]["result"]["isError"], false);
    assert_eq!(
        responses[4]["result"]["structuredContent"]["schema_version"],
        1
    );
    assert_eq!(responses[4]["result"]["structuredContent"]["valid"], true);

    assert_eq!(responses[5]["id"], 6);
    assert_eq!(
        responses[5]["result"]["structuredContent"]["conversion_matrix"]["svg"]["emf"],
        true
    );

    assert_eq!(responses[6]["id"], 7);
    assert_eq!(responses[6]["result"]["isError"], true);
    assert_eq!(
        responses[6]["result"]["structuredContent"]["kind"],
        "invalid_base64"
    );

    assert!(responses[7]["id"].is_null());
    assert_eq!(responses[7]["error"]["code"], -32700);
}

#[test]
fn claricle_conform_on_png_returns_the_png_12_report() {
    // The PNG conform fixture: the SIMPLE_SVG rasterized through the hub.
    let (png, _) = claricle::convert(
        SIMPLE_SVG.as_bytes(),
        claricle::Format::Svg,
        claricle::Format::Png,
    )
    .expect("svg -> png converts");
    let result = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(&png), "format": "png" }),
    );
    assert_eq!(result["isError"], false);
    let report = &result["structuredContent"];
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["producer"]["name"], "claricle");
    assert_eq!(report["profile"]["id"], "png-1.2");
    assert_eq!(report["valid"], true);
    assert_eq!(report["diagnostics"], json!([]));

    // The alias names the same profile; the default is the profile `png`.
    for profile in ["png", "png-1.2", "png1"] {
        let result = tool_call_result(
            "claricle_conform",
            json!({
                "bytes_base64": base64::encode(&png),
                "format": "png",
                "profile": profile
            }),
        );
        assert_eq!(result["isError"], false);
        assert_eq!(
            result["structuredContent"]["profile"]["id"], "png-1.2",
            "{profile}"
        );
    }

    // A corrupted IHDR CRC is a report finding, not a tool error.
    let mut corrupt = png.clone();
    corrupt[29] ^= 0xff;
    let result = tool_call_result(
        "claricle_conform",
        json!({ "bytes_base64": base64::encode(&corrupt), "format": "png" }),
    );
    assert_eq!(result["isError"], false);
    let report = &result["structuredContent"];
    assert_eq!(report["valid"], false);
    assert_eq!(report["diagnostics"][0]["requirement_id"], "png.IHDR.crc");
    assert_eq!(report["diagnostics"][0]["kind"], "integrity");

    // An undefined profile is a tool error.
    let result = tool_call_result(
        "claricle_conform",
        json!({
            "bytes_base64": base64::encode(&png),
            "format": "png",
            "profile": "bogus"
        }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "unknown_profile");
    assert_eq!(error["class"], "UnknownProfile");
    assert_eq!(error["format"], "png");
    assert_eq!(error["profile"], "bogus");
}

#[test]
fn claricle_convert_options_and_new_codecs() {
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\">\
<rect width=\"16\" height=\"16\" fill=\"#ff0000\"/></svg>";
    let result = tool_call_result(
        "claricle_convert",
        json!({
            "bytes_base64": base64::encode(svg.as_bytes()),
            "from": "svg",
            "to": "png",
            "options": {
                "resize": {"scale": 2.0},
                "background": [255, 255, 255, 255]
            }
        }),
    );
    assert_eq!(result["isError"], false, "{result}");
    let body = &result["structuredContent"];
    let png = base64::decode(
        body["bytes_base64"]
            .as_str()
            .expect("bytes_base64 is a string"),
    )
    .expect("PNG output is base64");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let width = u32::from_be_bytes(png[16..20].try_into().expect("IHDR width"));
    let height = u32::from_be_bytes(png[20..24].try_into().expect("IHDR height"));
    assert_eq!((width, height), (32, 32));
    assert!(body["loss"]["entries"]
        .as_array()
        .expect("loss entries is an array")
        .iter()
        .any(|entry| entry["code"] == "precision_reduced"));

    // New raster codec formats convert from and to PNG.
    for format in ["pnm", "tga", "qoi", "dds"] {
        let result = tool_call_result(
            "claricle_convert",
            json!({
                "bytes_base64": base64::encode(&png),
                "from": "png",
                "to": format
            }),
        );
        assert_eq!(result["isError"], false, "png -> {format}: {result}");
        assert_eq!(
            result["structuredContent"]["loss"]["faithful"], true,
            "png -> {format} is lossless"
        );
        let encoded = result["structuredContent"]["bytes_base64"]
            .as_str()
            .expect("bytes_base64 is a string");
        let result = tool_call_result(
            "claricle_convert",
            json!({
                "bytes_base64": encoded,
                "from": format,
                "to": "png"
            }),
        );
        assert_eq!(result["isError"], false, "{format} -> png: {result}");
        assert_eq!(
            result["structuredContent"]["loss"]["faithful"], true,
            "{format} -> png is lossless"
        );
    }

    // Invalid option value maps to the structured invalid_option error.
    let result = tool_call_result(
        "claricle_convert",
        json!({
            "bytes_base64": base64::encode(svg.as_bytes()),
            "from": "svg",
            "to": "png",
            "options": {"resize": {"scale": -1.0}}
        }),
    );
    let error = tool_error(&result);
    assert_eq!(error["kind"], "invalid_option");
    assert_eq!(error["class"], "ArgumentError");
    assert!(error["detail"].is_string());
}
