#![recursion_limit = "256"]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dvip_client;
mod dvip_cmd;
mod pic_codec;

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::Parser;
use futures_core::Stream;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use tokio_stream::wrappers::WatchStream;

use dvip_client::{parse_json_f64, parse_json_u32, BatchItem, SE650Client};
use dvip_cmd::{
    discover_switchers, discover_switchers_on_adapter, list_ipv4_adapters, parse_user_mem,
    SE650CommandClient,
};
use pic_codec::{
    analyze_pic_10bit, decode_mini_to_png, decode_pic_to_image, decode_pic_to_png,
    encode_image_to_mini, encode_image_to_pic, unpack_pic_ycbcr,
};

const INDEX_HTML: &str = include_str!("../../web/templates/index.html");
const FAVICON_PNG: &[u8] = include_bytes!("../../web/static/favicon.png");
const LOGO_ICON_PNG: &[u8] = include_bytes!("../../web/static/logo-icon.png");
const LOGO_TEXT_PNG: &[u8] = include_bytes!("../../web/static/logo-text.png");
const LOGO_MIX_PNG: &[u8] = include_bytes!("../../web/static/logo-mix.png");

#[derive(Parser, Debug)]
#[command(name = "se650remote", version, about = "Datavideo SE-650 Web Remote (Rust)")]
struct Args {
    /// SE-650 IP address (or "auto" to discover via UDP 5002)
    #[arg(long, default_value = "10.10.10.92")]
    ip: String,

    /// HTTP bind host
    #[arg(long, default_value = "0.0.0.0")]
    host: String,

    /// HTTP port
    #[arg(long, default_value_t = 5050)]
    port: u16,

    /// Run HTTP/SSE server only without opening native desktop GUI window
    #[arg(long, default_value_t = false)]
    headless: bool,
}

#[derive(Clone)]
struct AppState {
    client: Arc<SE650Client>,
    cmd_client: Arc<SE650CommandClient>,
}

struct ApiErr(StatusCode, String);

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn bad_req(msg: impl Into<String>) -> ApiErr {
    ApiErr(StatusCode::BAD_REQUEST, msg.into())
}

fn bad_gw(msg: impl Into<String>) -> ApiErr {
    ApiErr(StatusCode::BAD_GATEWAY, msg.into())
}

fn ok_true() -> Json<Value> {
    Json(json!({ "ok": true }))
}

struct SseStateStream {
    client: Arc<SE650Client>,
    rx: WatchStream<u64>,
    sent_initial: bool,
}

impl Stream for SseStateStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if !self.sent_initial {
            self.sent_initial = true;
            let data = self.client.get_snapshot().to_string();
            return Poll::Ready(Some(Ok(Event::default().data(data))));
        }
        match Pin::new(&mut self.rx).poll_next(cx) {
            Poll::Ready(Some(_)) => {
                let data = self.client.get_snapshot().to_string();
                Poll::Ready(Some(Ok(Event::default().data(data))))
            }
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

async fn run_blocking<F, T>(f: F) -> Result<T, ApiErr>
where
    F: FnOnce() -> Result<T, String> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| bad_gw(format!("Worker task failed: {e}")))?
        .map_err(bad_gw)
}

async fn page_index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn static_png(bytes: &'static [u8]) -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, HeaderValue::from_static("image/png"))],
        bytes,
    )
        .into_response()
}

async fn api_state(State(st): State<AppState>) -> Json<Value> {
    Json(st.client.get_snapshot())
}

async fn api_controls(State(st): State<AppState>) -> Json<Value> {
    Json(json!({ "controls": st.client.get_all_controls() }))
}

async fn api_events(
    State(st): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx: watch::Receiver<u64> = st.client.subscribe();
    let stream = SseStateStream {
        client: Arc::clone(&st.client),
        rx: WatchStream::from_changes(rx),
        sent_initial: false,
    };
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    )
}

fn json_u32_field(v: &Value, key: &str) -> Result<u32, ApiErr> {
    v.get(key)
        .ok_or_else(|| bad_req(format!("missing field '{key}'")))
        .and_then(|val| parse_json_u32(val).map_err(bad_req))
}

fn json_i64_field(v: &Value, key: &str) -> Result<i64, ApiErr> {
    let val = v
        .get(key)
        .ok_or_else(|| bad_req(format!("missing field '{key}'")))?;
    match val {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().map(|u| u as i64))
            .ok_or_else(|| bad_req(format!("invalid int '{key}'"))),
        Value::String(s) => {
            let t = s.trim();
            if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16).map_err(|e| bad_req(format!("invalid hex '{key}': {e}")))
            } else {
                t.parse::<i64>()
                    .map_err(|e| bad_req(format!("invalid int '{key}': {e}")))
            }
        }
        _ => Err(bad_req(format!("invalid int '{key}'"))),
    }
}

async fn api_pgm(State(st): State<AppState>, Json(v): Json<Value>) -> Result<Json<Value>, ApiErr> {
    let inp = json_u32_field(&v, "input")?;
    if inp > 5 {
        return Err(bad_req("input must be 0..5"));
    }
    st.client.set_pgm(inp).map_err(bad_gw)?;
    Ok(ok_true())
}

async fn api_pvw(State(st): State<AppState>, Json(v): Json<Value>) -> Result<Json<Value>, ApiErr> {
    let inp = json_u32_field(&v, "input")?;
    if inp > 5 {
        return Err(bad_req("input must be 0..5"));
    }
    st.client.set_pvw(inp).map_err(bad_gw)?;
    Ok(ok_true())
}

async fn api_mix_auto(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let inp = json_u32_field(&v, "input")?;
    if inp > 5 {
        return Err(bad_req("input must be 0..5"));
    }
    let client = Arc::clone(&st.client);
    let res = run_blocking(move || client.auto_mix_to(inp)).await?;
    Ok(Json(res))
}

async fn api_trans_type(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let mode = json_u32_field(&v, "mode")?;
    if mode > 2 {
        return Err(bad_req("mode must be 0, 1, or 2"));
    }
    st.client.set_trans_type(mode).map_err(bad_gw)?;
    Ok(ok_true())
}

async fn api_wipe_pattern(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let pat = json_u32_field(&v, "pattern")?;
    if !(1..=32).contains(&pat) {
        return Err(bad_req("pattern must be 1..32"));
    }
    st.client.set_wipe_pattern(pat).map_err(bad_gw)?;
    Ok(ok_true())
}

async fn api_user_mem(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let slot = json_u32_field(&v, "slot")?;
    if !(1..=99).contains(&slot) {
        return Err(bad_req("slot must be 1..99"));
    }
    st.client.recall_user_mem(slot).map_err(bad_gw)?;
    Ok(ok_true())
}

async fn api_tbar(State(st): State<AppState>, Json(v): Json<Value>) -> Result<Json<Value>, ApiErr> {
    let val = v
        .get("value")
        .ok_or_else(|| bad_req("missing field 'value'"))
        .and_then(|x| parse_json_f64(x).map_err(bad_req))?;
    st.client.set_tbar(val).map_err(bad_gw)?;
    Ok(ok_true())
}

async fn api_action(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let act = v
        .get("action")
        .and_then(|x| x.as_str())
        .unwrap_or_default();
    let res = match act {
        "auto" => st.client.trigger_auto(),
        "cut" => st.client.trigger_cut(),
        "dsk_auto" => st.client.trigger_dsk_auto(),
        "dsk_cut" => st.client.trigger_dsk_cut(),
        "ftb" => st.client.trigger_ftb(),
        "ftb_toggle_enable" => {
            let cur = st.client.get_ftb_enable();
            st.client.set_raw(0x0002008C, if cur != 0 { 0 } else { 1 })
        }
        _ => return Err(bad_req(format!("unknown action: {act}"))),
    };
    res.map_err(bad_gw)?;
    Ok(ok_true())
}

async fn api_toggle(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let cid = json_u32_field(&v, "cid")?;
    let val = json_u32_field(&v, "value")?;
    st.client.set_raw(cid, val).map_err(bad_gw)?;
    Ok(ok_true())
}

async fn api_procamp(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let inp = json_u32_field(&v, "input")?;
    if !(1..=4).contains(&inp) {
        return Err(bad_req("input must be 1..4"));
    }
    let opt_f = |k: &str| -> Result<Option<f64>, ApiErr> {
        match v.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(x) => parse_json_f64(x).map(Some).map_err(bad_req),
        }
    };
    let opt_u = |k: &str| -> Result<Option<u32>, ApiErr> {
        match v.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(x) => parse_json_u32(x).map(Some).map_err(bad_req),
        }
    };
    st.client
        .set_procamp(
            inp,
            opt_f("black")?,
            opt_f("chroma")?,
            opt_f("white")?,
            opt_u("freeze")?,
            opt_u("frame_mode")?,
            opt_u("remap")?,
        )
        .map_err(bad_gw)?;
    Ok(ok_true())
}

#[derive(Deserialize)]
struct SetPayload {
    #[serde(default)]
    items: Vec<BatchItem>,
}

async fn api_set(
    State(st): State<AppState>,
    Json(payload): Json<SetPayload>,
) -> Result<Json<Value>, ApiErr> {
    st.client.set_batch(payload.items).map_err(bad_gw)?;
    Ok(ok_true())
}

async fn api_raw(State(st): State<AppState>, Json(v): Json<Value>) -> Result<Json<Value>, ApiErr> {
    let cid = json_u32_field(&v, "cid")?;
    let is_float = v.get("is_float").and_then(|x| x.as_bool()).unwrap_or(false);
    let u32_val = if is_float {
        let f = v
            .get("value")
            .ok_or_else(|| bad_req("missing field 'value'"))
            .and_then(|x| parse_json_f64(x).map_err(bad_req))?;
        dvip_client::float_to_u32(f as f32)
    } else {
        json_u32_field(&v, "value")?
    };
    st.client.set_raw(cid, u32_val).map_err(bad_gw)?;
    Ok(ok_true())
}

async fn api_stills_list(State(st): State<AppState>) -> Json<Value> {
    let snap = st.client.get_snapshot();
    Json(json!({
        "slots": snap["stills_present"],
        "current_slot": snap["still_ctrl"]["slot"],
        "buf_src": snap["still_ctrl"]["buf_src"],
        "clips": snap["clips_present"],
    }))
}

fn validate_slot(slot: i64) -> Result<u32, ApiErr> {
    if !(1..=999).contains(&slot) {
        return Err(bad_req("slot must be 1..999"));
    }
    Ok(slot as u32)
}

async fn api_still_get_name(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
) -> Result<Json<Value>, ApiErr> {
    let slot = validate_slot(slot)?;
    let cmd = Arc::clone(&st.cmd_client);
    let name = run_blocking(move || cmd.get_name(1, slot)).await?;
    Ok(Json(json!({ "slot": slot, "name": name })))
}

async fn api_still_set_name(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let slot = validate_slot(slot)?;
    let name: String = v
        .get("name")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .chars()
        .take(12)
        .collect();
    let cmd = Arc::clone(&st.cmd_client);
    let name_c = name.clone();
    run_blocking(move || cmd.set_name(1, slot, &name_c)).await?;
    Ok(Json(json!({ "ok": true, "slot": slot, "name": name })))
}

async fn api_still_thumb(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
) -> Result<Response, ApiErr> {
    let slot = validate_slot(slot)?;
    let cmd = Arc::clone(&st.cmd_client);
    let png = run_blocking(move || {
        let mini = cmd.get_mini_pic(1, slot)?;
        decode_mini_to_png(&mini)
    })
    .await?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        png,
    )
        .into_response())
}

async fn api_still_export_png(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
) -> Result<Response, ApiErr> {
    let slot = validate_slot(slot)?;
    let cmd = Arc::clone(&st.cmd_client);
    let png = run_blocking(move || {
        let raw = cmd.get_still_pic(slot)?;
        decode_pic_to_png(&raw)
    })
    .await?;
    let disp = HeaderValue::from_str(&format!("attachment; filename=\"still{slot:03}.png\""))
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"));
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
            (header::CONTENT_DISPOSITION, disp),
        ],
        png,
    )
        .into_response())
}

async fn api_still_export_pic(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
) -> Result<Response, ApiErr> {
    let slot = validate_slot(slot)?;
    let cmd = Arc::clone(&st.cmd_client);
    let raw = run_blocking(move || cmd.get_still_pic(slot)).await?;
    let disp = HeaderValue::from_str(&format!("attachment; filename=\"still{slot:03}.pic\""))
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"));
    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            ),
            (header::CONTENT_DISPOSITION, disp),
        ],
        raw,
    )
        .into_response())
}

async fn api_still_analyze(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
) -> Result<Json<Value>, ApiErr> {
    let slot = validate_slot(slot)?;
    let cmd = Arc::clone(&st.cmd_client);
    let mut stats = run_blocking(move || {
        let raw = cmd.get_still_pic(slot)?;
        analyze_pic_10bit(&raw)
    })
    .await?;
    if let Some(obj) = stats.as_object_mut() {
        obj.insert("slot".to_string(), json!(slot));
    }
    Ok(Json(stats))
}

async fn api_still_import(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
    mut multipart: Multipart,
) -> Result<Json<Value>, ApiErr> {
    let slot = validate_slot(slot)?;
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut filename = String::new();
    let mut resize_mode = "fit".to_string();
    let mut standard: u32 = 0;
    let mut name = String::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| bad_req(format!("Multipart error: {e}")))?
    {
        let fname_field = field.name().unwrap_or("").to_string();
        if fname_field == "file" {
            filename = field.file_name().unwrap_or("").to_string();
            let data = field
                .bytes()
                .await
                .map_err(|e| bad_req(format!("File read error: {e}")))?;
            file_bytes = Some(data.to_vec());
        } else if fname_field == "resize_mode" {
            let txt = field.text().await.unwrap_or_default();
            if matches!(txt.as_str(), "fit" | "cover" | "stretch") {
                resize_mode = txt;
            }
        } else if fname_field == "standard" {
            if let Ok(txt) = field.text().await {
                if let Ok(s) = txt.trim().parse::<u32>() {
                    standard = s;
                }
            }
        } else if fname_field == "name" {
            if let Ok(txt) = field.text().await {
                name = txt.trim().chars().take(12).collect();
            }
        }
    }

    let raw_upload = file_bytes.ok_or_else(|| bad_req("file is required"))?;
    if filename.is_empty() {
        return Err(bad_req("file is required"));
    }
    if raw_upload.is_empty() {
        return Err(bad_req("uploaded file is empty"));
    }

    let cmd = Arc::clone(&st.cmd_client);
    let name_c = name.clone();
    let is_pic = filename.to_ascii_lowercase().ends_with(".pic");

    let (pic_bytes_len, mini_bytes_len) = tokio::task::spawn_blocking(move || {
        let (pic_bytes, mini_bytes) = if is_pic {
            unpack_pic_ycbcr(&raw_upload).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
            let img =
                decode_pic_to_image(&raw_upload).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
            let mini = encode_image_to_mini(&img);
            (raw_upload, mini)
        } else {
            let img = image::load_from_memory(&raw_upload)
                .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid image: {e}")))?;
            let pic = encode_image_to_pic(&img, standard, &resize_mode)
                .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
            let mini = encode_image_to_mini(&img);
            (pic, mini)
        };

        cmd.store_still_pic(slot, &pic_bytes)
            .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
        cmd.store_mini_pic(1, slot, &mini_bytes)
            .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
        if !name_c.is_empty() {
            cmd.set_name(1, slot, &name_c)
                .map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
        }
        Ok::<_, (StatusCode, String)>((pic_bytes.len(), mini_bytes.len()))
    })
    .await
    .map_err(|e| bad_gw(format!("Worker join failed: {e}")))?
    .map_err(|(code, msg)| ApiErr(code, msg))?;

    Ok(Json(json!({
        "ok": true,
        "slot": slot,
        "pic_bytes": pic_bytes_len,
        "mini_bytes": mini_bytes_len,
        "name": name,
    })))
}

async fn api_still_action(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let slot = validate_slot(json_i64_field(&v, "slot")?)?;
    let act = v
        .get("action")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let act_code = match act.as_str() {
        "load" => 1,
        "save" => 2,
        "grab" => 3,
        "delete" => 4,
        _ => return Err(bad_req(format!("unknown still action: {act}"))),
    };
    let buf_src = match v.get("buf_src") {
        None | Some(Value::Null) => None,
        Some(x) => Some(parse_json_u32(x).map_err(bad_req)?),
    };
    st.client
        .still_action(slot, act_code, buf_src)
        .map_err(bad_gw)?;
    Ok(Json(json!({ "ok": true, "slot": slot, "action": act })))
}

async fn api_usermem_export(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
) -> Result<Response, ApiErr> {
    let slot = validate_slot(slot)?;
    let cmd = Arc::clone(&st.cmd_client);
    let raw = run_blocking(move || cmd.get_user_mem(slot)).await?;
    let disp = HeaderValue::from_str(&format!("attachment; filename=\"dv{slot:03}.mem\""))
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"));
    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            ),
            (header::CONTENT_DISPOSITION, disp),
        ],
        raw,
    )
        .into_response())
}

async fn api_usermem_import(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
    mut multipart: Multipart,
) -> Result<Json<Value>, ApiErr> {
    let slot = validate_slot(slot)?;
    let mut raw_mem: Option<Vec<u8>> = None;
    let mut name = String::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| bad_req(format!("Multipart error: {e}")))?
    {
        let fname = field.name().unwrap_or("").to_string();
        if fname == "file" {
            let data = field
                .bytes()
                .await
                .map_err(|e| bad_req(format!("File read error: {e}")))?;
            raw_mem = Some(data.to_vec());
        } else if fname == "name" {
            if let Ok(txt) = field.text().await {
                name = txt.trim().chars().take(12).collect();
            }
        }
    }

    let raw = raw_mem.ok_or_else(|| bad_req("file is required"))?;
    if raw.is_empty() {
        return Err(bad_req("uploaded .mem is empty"));
    }
    let len = raw.len();
    let cmd = Arc::clone(&st.cmd_client);
    run_blocking(move || {
        cmd.store_user_mem(slot, &raw)?;
        if !name.is_empty() {
            cmd.set_name(0, slot, &name)?;
        }
        Ok(())
    })
    .await?;
    Ok(Json(json!({ "ok": true, "slot": slot, "bytes": len })))
}

async fn api_usermem_inspect(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
) -> Result<Json<Value>, ApiErr> {
    let slot = validate_slot(slot)?;
    let cmd = Arc::clone(&st.cmd_client);
    let mut info = run_blocking(move || {
        let raw = cmd.get_user_mem(slot)?;
        parse_user_mem(&raw)
    })
    .await?;
    if let Some(obj) = info.as_object_mut() {
        obj.insert("slot".to_string(), json!(slot));
    }
    Ok(Json(info))
}

async fn api_usermem_action(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let act = v
        .get("action")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if act == "save_system" {
        st.client.user_mem_action(1000, 2).map_err(bad_gw)?;
        return Ok(Json(json!({ "ok": true, "slot": 1000, "action": act })));
    }
    if act == "factory_default" {
        st.client.user_mem_action(0xFFFF_FFFF, 1).map_err(bad_gw)?;
        return Ok(Json(json!({ "ok": true, "slot": 0xFFFF_FFFFu32, "action": act })));
    }
    let slot = json_u32_field(&v, "slot")?;
    if !(1..=99).contains(&slot) {
        return Err(bad_req("slot must be 1..99"));
    }
    let act_code = match act.as_str() {
        "load" => 1,
        "store" => 2,
        "delete" => 3,
        _ => return Err(bad_req(format!("unknown usermem action: {act}"))),
    };
    st.client.user_mem_action(slot, act_code).map_err(bad_gw)?;
    Ok(Json(json!({ "ok": true, "slot": slot, "action": act })))
}

async fn api_chroma_auto(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let keyer = match v.get("keyer") {
        None | Some(Value::Null) => 0,
        Some(x) => parse_json_u32(x).map_err(bad_req)?,
    };
    if keyer > 1 {
        return Err(bad_req("keyer must be 0 or 1"));
    }
    let cmd = Arc::clone(&st.cmd_client);
    run_blocking(move || cmd.chroma_keyer_auto(keyer)).await?;
    Ok(Json(json!({ "ok": true, "keyer": keyer })))
}

#[derive(Deserialize)]
struct IdxQuery {
    #[serde(default)]
    idx: Option<i64>,
}

async fn api_input_names_get(
    State(st): State<AppState>,
    Query(q): Query<IdxQuery>,
) -> Result<Json<Value>, ApiErr> {
    let idx_i = q.idx.unwrap_or(0);
    if !(0..=999).contains(&idx_i) {
        return Err(bad_req("idx must be 0..999"));
    }
    let idx = idx_i as u32;
    let cmd = Arc::clone(&st.cmd_client);
    let (names, live_names) = run_blocking(move || {
        let mut names = cmd.get_input_names(idx)?;
        let mut live_names = Vec::new();
        if idx == 0 {
            if let Ok(lv) = cmd.get_all_live_input_names(4) {
                for (i, nm) in lv.iter().enumerate() {
                    if !nm.is_empty() && i < names.len() {
                        names[i] = nm.clone();
                    }
                }
                live_names = lv;
            }
        }
        Ok((names, live_names))
    })
    .await?;
    Ok(Json(json!({
        "idx": idx,
        "names": names,
        "live_names": live_names,
    })))
}

async fn api_input_names_set(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let idx_i = match v.get("idx") {
        None | Some(Value::Null) => 0,
        Some(_) => json_i64_field(&v, "idx")?,
    };
    if !(0..=999).contains(&idx_i) {
        return Err(bad_req("idx must be 0..999"));
    }
    let idx = idx_i as u32;
    let arr = v
        .get("names")
        .and_then(|x| x.as_array())
        .ok_or_else(|| bad_req("names list required"))?;
    if arr.is_empty() {
        return Err(bad_req("names list required"));
    }
    let names: Vec<String> = arr
        .iter()
        .map(|x| {
            let s = match x {
                Value::String(st) => st.clone(),
                other => other.to_string(),
            };
            s.chars().take(16).collect()
        })
        .collect();
    let save_system = v
        .get("save_system")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);

    let names_for_res: Vec<String> = names.iter().take(16).cloned().collect();
    let cmd = Arc::clone(&st.cmd_client);
    run_blocking(move || {
        if idx == 0 {
            for i in 1..=names.len().min(4) {
                let n15: String = names[i - 1].chars().take(15).collect();
                cmd.set_live_input_name(i as u32, &n15)?;
            }
        }
        cmd.store_input_names(&names, idx)
    })
    .await?;

    if save_system {
        st.client.user_mem_action(1000, 2).map_err(bad_gw)?;
    }
    Ok(Json(json!({
        "ok": true,
        "idx": idx,
        "names": names_for_res,
        "live_updated": idx == 0,
    })))
}

async fn api_clip_thumb(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
) -> Result<Response, ApiErr> {
    let slot = validate_slot(slot)?;
    let cmd = Arc::clone(&st.cmd_client);
    let png = run_blocking(move || {
        let mini = cmd.get_mini_pic(2, slot)?;
        decode_mini_to_png(&mini)
    })
    .await?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("image/png")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        png,
    )
        .into_response())
}

async fn api_clip_name(
    State(st): State<AppState>,
    Path(slot): Path<i64>,
) -> Result<Json<Value>, ApiErr> {
    let slot = validate_slot(slot)?;
    let cmd = Arc::clone(&st.cmd_client);
    let name = run_blocking(move || cmd.get_name(2, slot)).await?;
    Ok(Json(json!({ "slot": slot, "name": name })))
}

#[derive(Deserialize)]
struct DiscoverQuery {
    #[serde(default)]
    adapter: Option<String>,
}

async fn api_adapters(State(st): State<AppState>) -> Result<Json<Value>, ApiErr> {
    let current_ip = st.client.get_ip();
    let adapters = run_blocking(move || Ok(list_ipv4_adapters())).await?;
    Ok(Json(json!({ "adapters": adapters, "current_ip": current_ip })))
}

async fn api_discover(
    State(st): State<AppState>,
    Query(q): Query<DiscoverQuery>,
) -> Result<Json<Value>, ApiErr> {
    let target = st.client.get_ip();
    let adapter_label = q.adapter.clone().unwrap_or_else(|| "all".to_string());
    let adapter_arg = q.adapter;
    let switchers = run_blocking(move || {
        Ok(discover_switchers_on_adapter(
            1500,
            adapter_arg.as_deref(),
            Some(&target),
        ))
    })
    .await?;
    Ok(Json(json!({ "switchers": switchers, "adapter": adapter_label })))
}

async fn api_connect(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let raw_ip = v
        .get("ip")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let parsed: std::net::Ipv4Addr = raw_ip
        .parse()
        .map_err(|_| bad_req("Invalid IPv4 address"))?;
    let ip_s = parsed.to_string();
    st.client.set_ip(ip_s.clone());
    st.cmd_client.set_ip(ip_s.clone());
    Ok(Json(json!({ "ok": true, "ip": ip_s })))
}

async fn api_menu_cmd(
    State(st): State<AppState>,
    Json(v): Json<Value>,
) -> Result<Json<Value>, ApiErr> {
    let menu_cmd = json_u32_field(&v, "cmd")?;
    let cmd = Arc::clone(&st.cmd_client);
    run_blocking(move || cmd.send_menu_command(menu_cmd)).await?;
    Ok(Json(json!({ "ok": true, "cmd": menu_cmd })))
}

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/", get(page_index))
        .route("/about", get(page_index))
        .route("/static/favicon.png", get(|| static_png(FAVICON_PNG)))
        .route("/static/logo-icon.png", get(|| static_png(LOGO_ICON_PNG)))
        .route("/static/logo-text.png", get(|| static_png(LOGO_TEXT_PNG)))
        .route("/static/logo-mix.png", get(|| static_png(LOGO_MIX_PNG)))
        .route("/api/state", get(api_state))
        .route("/api/controls", get(api_controls))
        .route("/api/events", get(api_events))
        .route("/api/pgm", post(api_pgm))
        .route("/api/pvw", post(api_pvw))
        .route("/api/mix-auto", post(api_mix_auto))
        .route("/api/trans-type", post(api_trans_type))
        .route("/api/wipe-pattern", post(api_wipe_pattern))
        .route("/api/user-mem", post(api_user_mem))
        .route("/api/tbar", post(api_tbar))
        .route("/api/action", post(api_action))
        .route("/api/toggle", post(api_toggle))
        .route("/api/procamp", post(api_procamp))
        .route("/api/set", post(api_set))
        .route("/api/raw", post(api_raw))
        .route("/api/stills", get(api_stills_list))
        .route(
            "/api/stills/{slot}/name",
            get(api_still_get_name).post(api_still_set_name),
        )
        .route("/api/stills/{slot}/thumb.png", get(api_still_thumb))
        .route("/api/stills/{slot}/export.png", get(api_still_export_png))
        .route("/api/stills/{slot}/export.pic", get(api_still_export_pic))
        .route("/api/stills/{slot}/analyze", get(api_still_analyze))
        .route("/api/stills/{slot}/import", post(api_still_import))
        .route("/api/stills/action", post(api_still_action))
        .route("/api/usermems/{slot}/export", get(api_usermem_export))
        .route("/api/usermems/{slot}/import", post(api_usermem_import))
        .route("/api/usermems/{slot}/inspect", get(api_usermem_inspect))
        .route("/api/usermems/action", post(api_usermem_action))
        .route("/api/chroma-auto", post(api_chroma_auto))
        .route(
            "/api/input-names",
            get(api_input_names_get).post(api_input_names_set),
        )
        .route("/api/clips/{slot}/thumb.png", get(api_clip_thumb))
        .route("/api/clips/{slot}/name", get(api_clip_name))
        .route("/api/adapters", get(api_adapters))
        .route("/api/discover", get(api_discover))
        .route("/api/connect", post(api_connect))
        .route("/api/menu-cmd", post(api_menu_cmd))
        .layer(DefaultBodyLimit::max(32 * 1024 * 1024))
        .with_state(state)
}

fn load_window_icon() -> Option<tao::window::Icon> {
    let img = image::load_from_memory(LOGO_ICON_PNG).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    tao::window::Icon::from_rgba(rgba.into_raw(), w, h).ok()
}

fn open_external_url(url: &str) {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
}

fn main() {
    let args = Args::parse();

    let ip = if args.ip.eq_ignore_ascii_case("auto") {
        let found = discover_switchers(1500, None);
        if let Some(first) = found.first() {
            first["ip"].as_str().unwrap_or("10.10.10.92").to_string()
        } else {
            "10.10.10.92".to_string()
        }
    } else {
        args.ip.clone()
    };

    let client = SE650Client::new(ip.clone(), 5009);
    client.start();

    let client_for_port = Arc::clone(&client);
    let cmd_client = Arc::new(SE650CommandClient::new(
        ip.clone(),
        5009,
        Arc::new(move || client_for_port.get_cmd_port()),
    ));

    let state = AppState {
        client: Arc::clone(&client),
        cmd_client,
    };
    let app = build_router(state);

    let (port_tx, port_rx) = std::sync::mpsc::channel::<Result<u16, String>>();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    let bind_host = args.host.clone();
    let req_port = args.port;
    let headless = args.headless;
    let srv_client = Arc::clone(&client);

    let server_handle = std::thread::Builder::new()
        .name("se650-http".to_string())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("failed to build tokio runtime");
            rt.block_on(async move {
                let primary_addr = format!("{bind_host}:{req_port}");
                let listener = match tokio::net::TcpListener::bind(&primary_addr).await {
                    Ok(l) => l,
                    Err(err) if !headless => {
                        match tokio::net::TcpListener::bind("127.0.0.1:0").await {
                            Ok(l) => l,
                            Err(err2) => {
                                let _ = port_tx.send(Err(format!(
                                    "Failed to bind {primary_addr} ({err}) or fallback ({err2})"
                                )));
                                return;
                            }
                        }
                    }
                    Err(err) => {
                        let _ = port_tx.send(Err(format!("Failed to bind {primary_addr}: {err}")));
                        return;
                    }
                };
                let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(req_port);
                let _ = port_tx.send(Ok(bound_port));

                let shutdown_fut = async move {
                    if headless {
                        let _ = tokio::signal::ctrl_c().await;
                        println!("\n[se650remote] Shutting down...");
                    } else {
                        let _ = shutdown_rx.await;
                    }
                    srv_client.stop();
                };

                if let Err(err) = axum::serve(listener, app)
                    .with_graceful_shutdown(shutdown_fut)
                    .await
                {
                    eprintln!("[se650remote] server error: {err}");
                }
            });
        })
        .expect("failed to spawn HTTP server thread");

    let bound_port = port_rx
        .recv()
        .expect("server thread exited before binding")
        .unwrap_or_else(|e| panic!("{e}"));

    if headless {
        println!("============================================================");
        println!(" se650remote v{} (Rust Headless Server)", env!("CARGO_PKG_VERSION"));
        println!(" Copyright Emji Jaya | Developed by thonilux");
        println!(" SE-650 Target : {ip}:5009");
        println!(" Local Web UI  : http://127.0.0.1:{bound_port}");
        println!(" LAN Bind      : http://{}:{bound_port}", args.host);
        println!(" Press Ctrl+C to quit");
        println!("============================================================");
        let _ = server_handle.join();
        return;
    }

    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::WindowBuilder;
    use wry::WebViewBuilder;

    #[derive(Debug, Clone, Copy)]
    enum UserEvent {
        Close,
        Minimize,
        ToggleMaximize,
        DragWindow,
    }

    #[cfg(target_os = "windows")]
    use tao::platform::windows::WindowBuilderExtWindows;

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let builder = WindowBuilder::new()
        .with_title("se650remote — Datavideo SE-650 Remote")
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(true)
        .with_inner_size(LogicalSize::new(1260.0, 670.0))
        .with_min_inner_size(LogicalSize::new(960.0, 620.0))
        .with_window_icon(load_window_icon());

    #[cfg(target_os = "windows")]
    let builder = builder
        .with_no_redirection_bitmap(true)
        .with_undecorated_shadow(false);

    let window = builder
        .build(&event_loop)
        .expect("failed to build desktop window");

    let url = format!("http://127.0.0.1:{bound_port}/?desktop=1");
    let _webview = WebViewBuilder::new()
        .with_url(&url)
        .with_transparent(true)
        .with_ipc_handler(move |req| {
            let msg = req.body().as_str();
            match msg {
                "close" => {
                    let _ = proxy.send_event(UserEvent::Close);
                }
                "minimize" => {
                    let _ = proxy.send_event(UserEvent::Minimize);
                }
                "maximize" => {
                    let _ = proxy.send_event(UserEvent::ToggleMaximize);
                }
                "drag" => {
                    let _ = proxy.send_event(UserEvent::DragWindow);
                }
                _ => {}
            }
        })
        .with_new_window_req_handler(|target_url| {
            open_external_url(&target_url);
            false
        })
        .build(&window)
        .expect("failed to build WebView2 window");

    let mut shutdown_tx = Some(shutdown_tx);
    let gui_client = Arc::clone(&client);
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _ = &_webview;
        match event {
            Event::UserEvent(UserEvent::DragWindow) => {
                let _ = window.drag_window();
            }
            Event::UserEvent(UserEvent::Minimize) => {
                window.set_minimized(true);
            }
            Event::UserEvent(UserEvent::ToggleMaximize) => {
                window.set_maximized(!window.is_maximized());
            }
            Event::UserEvent(UserEvent::Close)
            | Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                gui_client.stop();
                if let Some(tx) = shutdown_tx.take() {
                    let _ = tx.send(());
                }
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
