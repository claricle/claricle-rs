//! JSON-RPC 2.0 over MCP's stdio transport: message dispatch and the
//! newline-delimited stdio loop.
//!
//! MCP's stdio transport frames messages as newline-delimited JSON-RPC 2.0
//! objects: one JSON message per line on stdin, one response per line on
//! stdout, and no embedded newlines. [`handle_message`] dispatches one
//! parsed message (`initialize`, `notifications/initialized`, `ping`,
//! `tools/list`, `tools/call`); [`handle_line`] adds JSON parse-error
//! handling; [`serve`] drives the loop over any [`BufRead`] / [`Write`] pair.
//! Neither a malformed line nor an unknown method ever ends the loop.

use std::io::{self, BufRead, Write};

use serde_json::{json, Map, Value};

use crate::tools::{self, CallError};

/// The server name reported in `initialize`'s `serverInfo`.
pub const SERVER_NAME: &str = "claricle-mcp";
/// The server version reported in `initialize`'s `serverInfo`.
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The protocol version answered when the client requests one the server
/// does not know.
pub const DEFAULT_PROTOCOL_VERSION: &str = "2025-03-26";
/// The MCP protocol versions this server accepts and echoes back: the
/// original `2024-11-05` revision, the `2025-03-26` revision (streamable
/// HTTP / structured tool results), and the `2025-06-18` revision.
pub const SUPPORTED_PROTOCOL_VERSIONS: [&str; 3] = ["2024-11-05", "2025-03-26", "2025-06-18"];

/// JSON-RPC 2.0 parse error.
pub const PARSE_ERROR: i64 = -32700;
/// JSON-RPC 2.0 invalid request error.
pub const INVALID_REQUEST: i64 = -32600;
/// JSON-RPC 2.0 method not found error.
pub const METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC 2.0 invalid params error.
pub const INVALID_PARAMS: i64 = -32602;
/// JSON-RPC 2.0 internal error.
pub const INTERNAL_ERROR: i64 = -32603;

/// A protocol-level failure inside a request handler, rendered as a
/// JSON-RPC error object.
struct RpcFailure {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl RpcFailure {
    fn invalid_params(detail: impl AsRef<str>) -> Self {
        Self {
            code: INVALID_PARAMS,
            message: format!("Invalid params: {}", detail.as_ref()),
            data: None,
        }
    }
}

/// Handles one stdio line: skips blank lines, turns unparseable JSON into a
/// `-32700` parse error response, and dispatches parsed messages through
/// [`handle_message`].
///
/// Returns `None` for blank lines and notifications (which get no
/// response); returns the JSON-RPC response object otherwise. This function
/// never panics, whatever the input.
#[must_use]
pub fn handle_line(line: &str) -> Option<Value> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(message) => handle_message(&message),
        Err(error) => Some(error_response(
            Value::Null,
            PARSE_ERROR,
            format!("Parse error: {error}"),
            None,
        )),
    }
}

/// Dispatches one parsed JSON-RPC 2.0 message.
///
/// Returns `None` for notifications (messages without an `id` member,
/// including `notifications/initialized`). Returns the JSON-RPC response
/// object for requests and for malformed messages: `-32700` is produced by
/// [`handle_line`], `-32600` for invalid requests, `-32601` for unknown
/// methods, and `-32602` for unknown tools and invalid tool arguments.
/// Tool execution failures are reported inside a successful JSON-RPC
/// response as an `isError: true` tool result with structured content.
/// This function never panics, whatever the message.
#[must_use]
pub fn handle_message(message: &Value) -> Option<Value> {
    let Some(object) = message.as_object() else {
        return Some(error_response(
            Value::Null,
            INVALID_REQUEST,
            "Invalid Request: expected a JSON object".into(),
            None,
        ));
    };
    let Some(id) = object.get("id").cloned() else {
        // A JSON-RPC notification (`notifications/initialized`, ...) is
        // never answered.
        return None;
    };
    match object.get("jsonrpc") {
        Some(Value::String(version)) if version == "2.0" => {}
        _ => {
            return Some(error_response(
                id,
                INVALID_REQUEST,
                "Invalid Request: `jsonrpc` must be \"2.0\"".into(),
                None,
            ));
        }
    }
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return Some(error_response(
            id,
            INVALID_REQUEST,
            "Invalid Request: `method` must be a string".into(),
            None,
        ));
    };
    let params = object.get("params");
    match method {
        "initialize" => match initialize_result(params) {
            Ok(result) => Some(success_response(id, result)),
            Err(failure) => Some(error_response(
                id,
                failure.code,
                failure.message,
                failure.data,
            )),
        },
        "notifications/initialized" => Some(success_response(id, json!({}))),
        "ping" => Some(success_response(id, json!({}))),
        "tools/list" => Some(success_response(
            id,
            json!({ "tools": tools::definitions() }),
        )),
        "tools/call" => match handle_tools_call(params) {
            Ok(result) => Some(success_response(id, result)),
            Err(failure) => Some(error_response(
                id,
                failure.code,
                failure.message,
                failure.data,
            )),
        },
        _ => Some(error_response(
            id,
            METHOD_NOT_FOUND,
            format!("Method not found: {method}"),
            None,
        )),
    }
}

/// Drives the MCP stdio loop: reads newline-delimited JSON-RPC messages from
/// `reader` and writes one compact JSON response line per request to
/// `writer`, flushing after each response.
///
/// Blank lines and notifications produce no output; malformed input
/// produces a JSON-RPC error response and the loop continues.
///
/// # Errors
///
/// Returns the underlying I/O error if reading, writing or flushing fails.
pub fn serve<R: BufRead, W: Write>(mut reader: R, mut writer: W) -> io::Result<()> {
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let read = reader.read_until(b'\n', &mut buffer)?;
        if read == 0 {
            break;
        }
        // Invalid UTF-8 becomes replacement characters and then a JSON parse
        // error response; it never ends the loop.
        let line = String::from_utf8_lossy(&buffer);
        let Some(response) = handle_line(&line) else {
            continue;
        };
        let serialized = serde_json::to_string(&response).map_err(io::Error::other)?;
        writer.write_all(serialized.as_bytes())?;
        writer.write_all(b"\n")?;
        writer.flush()?;
    }
    Ok(())
}

/// Handles the `initialize` request: negotiates the protocol version and
/// advertises the `tools` capability.
fn initialize_result(params: Option<&Value>) -> Result<Value, RpcFailure> {
    let requested = match params {
        None | Some(Value::Null) => None,
        Some(Value::Object(object)) => match object.get("protocolVersion") {
            None | Some(Value::Null) => None,
            Some(Value::String(version)) => Some(version.as_str()),
            Some(_) => {
                return Err(RpcFailure::invalid_params(
                    "`protocolVersion` must be a string",
                ));
            }
        },
        Some(_) => {
            return Err(RpcFailure::invalid_params(
                "initialize params must be an object",
            ));
        }
    };
    let protocol_version = requested
        .filter(|version| SUPPORTED_PROTOCOL_VERSIONS.contains(version))
        .unwrap_or(DEFAULT_PROTOCOL_VERSION);
    Ok(json!({
        "protocolVersion": protocol_version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION },
        "instructions": "The claricle hub: convert between svg, emf, cgm, pdf, ps, wmf, png, dib, jpeg, webp, tiff, gif, bmp, avif, jxl, heic, psd, pnm, tga, qoi, dds and qr through the Eikogram/Eikopixel/Eikomatrix super-models (with optional ConvertOptions: resize, color, tracing, background; optional PDF page selection), list the supported conversion matrix, and run diagnostics-v1 conformance lenses (pdf, cgm, ps, svg, png, emf). File bytes travel as standard base64 in bytes_base64.",
    }))
}

/// Handles a `tools/call` request's `params` object: validates its shape,
/// calls the tool, and wraps the outcome as a tool result (`isError: false`
/// with structured content on success, `isError: true` with the structured
/// error body on a tool failure).
fn handle_tools_call(params: Option<&Value>) -> Result<Value, RpcFailure> {
    let object = match params {
        Some(Value::Object(object)) => object,
        Some(_) => {
            return Err(RpcFailure::invalid_params(
                "tools/call `params` must be an object",
            ));
        }
        None => {
            return Err(RpcFailure::invalid_params(
                "tools/call requires `params.name`",
            ))
        }
    };
    let Some(name) = object.get("name").and_then(Value::as_str) else {
        return Err(RpcFailure::invalid_params("`params.name` must be a string"));
    };
    let arguments = match object.get("arguments") {
        None | Some(Value::Null) => Value::Null,
        Some(value @ Value::Object(_)) => value.clone(),
        Some(_) => {
            return Err(RpcFailure::invalid_params(
                "`params.arguments` must be an object",
            ));
        }
    };
    match tools::call_tool(name, &arguments) {
        Ok(result) => Ok(tool_result(result)),
        Err(CallError::Tool(error)) => Ok(tool_error_result(&error)),
        Err(CallError::UnknownTool(name)) => Err(RpcFailure {
            code: INVALID_PARAMS,
            message: format!("Unknown tool: {name}"),
            data: Some(json!({ "tool": name })),
        }),
        Err(CallError::InvalidParams(detail)) => Err(RpcFailure::invalid_params(detail)),
    }
}

/// A successful tool result: the JSON body as text content and as
/// `structuredContent`.
fn tool_result(result: Value) -> Value {
    let text = result.to_string();
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": result,
        "isError": false,
    })
}

/// A failed tool result: `isError: true` with the structured error body
/// (`kind`, `class`, `message`, variant fields) as `structuredContent` and
/// as the text content.
fn tool_error_result(error: &tools::ToolError) -> Value {
    let body = error.to_json();
    let text = body.to_string();
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": body,
        "isError": true,
    })
}

fn success_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error_response(id: Value, code: i64, message: String, data: Option<Value>) -> Value {
    let mut error = Map::new();
    error.insert("code".into(), Value::from(code));
    error.insert("message".into(), Value::String(message));
    if let Some(data) = data {
        error.insert("data".into(), data);
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": Value::Object(error) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn request(id: Value, method: &str, params: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    #[test]
    fn initialize_negotiates_the_protocol_version() {
        for version in SUPPORTED_PROTOCOL_VERSIONS {
            let response = handle_message(&request(
                json!(1),
                "initialize",
                json!({ "protocolVersion": version, "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }),
            ))
            .expect("initialize is a request");
            let result = &response["result"];
            assert_eq!(result["protocolVersion"], version);
            assert_eq!(result["serverInfo"]["name"], SERVER_NAME);
            assert_eq!(result["serverInfo"]["version"], SERVER_VERSION);
            assert_eq!(result["capabilities"]["tools"]["listChanged"], false);
        }

        // An unknown protocol version answers the server's default.
        let response = handle_message(&request(
            json!(2),
            "initialize",
            json!({ "protocolVersion": "1999-01-01" }),
        ))
        .expect("initialize is a request");
        assert_eq!(
            response["result"]["protocolVersion"],
            DEFAULT_PROTOCOL_VERSION
        );

        // A non-string protocolVersion is an invalid-params error.
        let response = handle_message(&request(
            json!(3),
            "initialize",
            json!({ "protocolVersion": 7 }),
        ))
        .expect("initialize is a request");
        assert_eq!(response["error"]["code"], INVALID_PARAMS);
    }

    #[test]
    fn notifications_get_no_response() {
        let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(handle_message(&initialized).is_none());
        let unknown =
            json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": {} });
        assert!(handle_message(&unknown).is_none());
    }

    #[test]
    fn ping_and_tools_list_work() {
        let response =
            handle_message(&request(json!(1), "ping", json!({}))).expect("ping is a request");
        assert_eq!(response["result"], json!({}));
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], 1);

        let response = handle_message(&request(json!("list"), "tools/list", json!({})))
            .expect("tools/list is a request");
        let tools = response["result"]["tools"]
            .as_array()
            .expect("tools is an array");
        assert_eq!(tools.len(), 5);
        assert_eq!(tools[0]["name"], "claricle_formats");
        assert_eq!(tools[2]["name"], "claricle_convert");
        assert_eq!(
            tools[2]["inputSchema"]["required"],
            json!(["bytes_base64", "from", "to"])
        );
        assert_eq!(tools[4]["name"], "claricle_repair");
        assert_eq!(
            tools[4]["inputSchema"]["required"],
            json!(["bytes_base64", "format"])
        );
    }

    #[test]
    fn protocol_errors_use_the_json_rpc_codes() {
        let unknown_method = handle_message(&request(json!(1), "resources/list", json!({})))
            .expect("unknown method is a request");
        assert_eq!(unknown_method["error"]["code"], METHOD_NOT_FOUND);
        assert_eq!(unknown_method["id"], 1);

        let missing_name =
            handle_message(&request(json!(2), "tools/call", json!({ "arguments": {} })))
                .expect("tools/call is a request");
        assert_eq!(missing_name["error"]["code"], INVALID_PARAMS);

        let bad_arguments = handle_message(&request(
            json!(3),
            "tools/call",
            json!({ "name": "claricle_supports", "arguments": [] }),
        ))
        .expect("tools/call is a request");
        assert_eq!(bad_arguments["error"]["code"], INVALID_PARAMS);

        let unknown_tool = handle_message(&request(
            json!(4),
            "tools/call",
            json!({ "name": "claricle_nope", "arguments": {} }),
        ))
        .expect("tools/call is a request");
        assert_eq!(unknown_tool["error"]["code"], INVALID_PARAMS);
        assert_eq!(
            unknown_tool["error"]["message"],
            "Unknown tool: claricle_nope"
        );

        let missing_arg = handle_message(&request(
            json!(5),
            "tools/call",
            json!({ "name": "claricle_supports", "arguments": { "from": "svg" } }),
        ))
        .expect("tools/call is a request");
        assert_eq!(missing_arg["error"]["code"], INVALID_PARAMS);
        assert!(missing_arg["error"]["message"]
            .as_str()
            .expect("message is a string")
            .contains("`to`"));

        let parse_error = handle_line("{not json").expect("a parse error is answered");
        assert_eq!(parse_error["error"]["code"], PARSE_ERROR);
        assert!(parse_error["id"].is_null());
        assert!(handle_line("   ").is_none());

        let not_object = handle_message(&json!(42)).expect("an invalid request is answered");
        assert_eq!(not_object["error"]["code"], INVALID_REQUEST);
        let wrong_version = handle_message(&json!({
            "jsonrpc": "1.0", "id": 1, "method": "ping"
        }))
        .expect("an invalid request is answered");
        assert_eq!(wrong_version["error"]["code"], INVALID_REQUEST);
        let no_method = handle_message(&json!({ "jsonrpc": "2.0", "id": 1 }))
            .expect("an invalid request is answered");
        assert_eq!(no_method["error"]["code"], INVALID_REQUEST);
    }

    #[test]
    fn serve_answers_every_line_and_survives_bad_input() {
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n",
            "{not json\n",
            "\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"nope\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n",
        );
        let mut output = Vec::new();
        serve(Cursor::new(input.as_bytes()), &mut output)
            .expect("serving in-memory input succeeds");
        let text = String::from_utf8(output).expect("responses are UTF-8");
        let responses: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).expect("each response line is JSON"))
            .collect();
        assert_eq!(responses.len(), 4);
        assert_eq!(responses[0]["id"], 1);
        assert_eq!(responses[0]["result"], json!({}));
        assert_eq!(responses[1]["error"]["code"], PARSE_ERROR);
        assert!(responses[1]["id"].is_null());
        assert_eq!(responses[2]["error"]["code"], METHOD_NOT_FOUND);
        assert_eq!(responses[3]["id"], 3);
        assert_eq!(responses[3]["result"], json!({}));
    }

    #[test]
    fn serve_survives_invalid_utf8_lines() {
        let mut input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n\xff\xfe\n".to_vec();
        input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n");
        let mut output = Vec::new();
        serve(Cursor::new(input), &mut output).expect("serving in-memory input succeeds");
        let text = String::from_utf8(output).expect("responses are UTF-8");
        let responses: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).expect("each response line is JSON"))
            .collect();
        assert_eq!(responses.len(), 3);
        assert_eq!(responses[0]["id"], 1);
        assert_eq!(responses[1]["error"]["code"], PARSE_ERROR);
        assert_eq!(responses[2]["id"], 2);
    }
}
