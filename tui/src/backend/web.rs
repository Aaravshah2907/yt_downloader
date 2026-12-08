use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::native::NativeRustBackend;
use super::{BackendClient, DownloadRequest, RedownloadRequest};

const INDEX_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"><title>ruytdl Web Dashboard</title>
<style>
  :root { --bg:#090D16; --surface:#0F172A; --border:#334155; --text:#F0F8FF; --muted:#94A3B8; --accent:#00E5FF; --warn:#FACC15; --danger:#991B1B; }
  body { margin:0; font-family:ui-sans-serif,system-ui,sans-serif; background:var(--bg); color:var(--text); padding:20px; }
  h1 { margin:0 0 12px; color:var(--accent); font-size:20px; }
  .grid { display:grid; grid-template-columns:1fr 1fr; gap:16px; }
  .card { background:var(--surface); border:1px solid var(--border); border-radius:8px; padding:14px; }
  input,select,button { background:#1E293B; color:var(--text); border:1px solid var(--border); border-radius:6px; padding:7px 10px; margin:4px 4px 4px 0; }
  button { cursor:pointer; border-color:var(--accent); }
  button:hover { background:var(--accent); color:var(--bg); }
  pre { background:#060911; padding:10px; border-radius:6px; max-height:260px; overflow:auto; font-size:12px; color:var(--muted); }
  table { width:100%; border-collapse:collapse; font-size:13px; }
  td,th { border-bottom:1px solid var(--border); padding:6px; text-align:left; }
</style>
</head>
<body>
<h1>ruytdl — Native Rust Web Dashboard</h1>
<div class="grid">
  <div class="card">
    <h3>Download</h3>
    <input id="url" placeholder="YouTube URL" style="width:92%"><br>
    <select id="media"><option value="audio">audio</option><option value="video">video</option></select>
    <select id="codec"><option value="opus">opus</option><option value="mp3">mp3</option><option value="m4a">m4a</option></select>
    <select id="quality"><option value="320k">320k</option><option value="256k">256k</option><option value="128k">128k</option><option value="1080p">1080p</option><option value="720p">720p</option></select>
    <label><input type="checkbox" id="dl_dry"> Dry-run</label><br>
    <button onclick="startDl()">Download</button>
    <button onclick="previewInfo()">Info</button>
    <button onclick="cancelJob()">Cancel</button>
    <pre id="status">Idle</pre>
  </div>
  <div class="card">
    <h3>Maintenance</h3>
    <label><input type="checkbox" id="m_dry" checked> Dry-run</label><br>
    <button onclick="maint('prune')">Prune</button>
    <button onclick="maint('repair')">Repair</button>
    <button onclick="maint('backfill')">Backfill Tags</button>
    <button onclick="maint('lyrics')">Sync Lyrics</button>
    <button onclick="maint('optimize')">Optimize</button>
    <button onclick="maint('review')">Review Metadata</button>
    <pre id="mout">Ready.</pre>
  </div>
</div>
<div class="card" style="margin-top:16px">
  <h3>Tracked Library <button onclick="loadAll()">Refresh</button></h3>
  <table><thead><tr><th>Title</th><th>Kind</th><th>Status</th><th>Actions</th></tr></thead><tbody id="hist"></tbody></table>
</div>
<script>
async function api(path, body){
  const opt = body ? {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify(body)} : {};
  const r = await fetch(path, opt);
  return r.json();
}
async function startDl(){
  const res = await api('/api/download',{url:url.value,media_type:media.value,codec:codec.value,quality:quality.value,playlist:false,channel:false,compact:true,auto_po_token:false,no_musicbrainz:false,no_alerts:false,dry_run:dl_dry.checked});
  status.textContent = JSON.stringify(res,null,2);
}
async function previewInfo(){ status.textContent = JSON.stringify(await api('/api/info',{url:url.value,playlist:false}),null,2); }
async function cancelJob(){ await api('/api/cancel',{}); }
async function maint(op){
  mout.textContent = 'Running ' + op + '...';
  const res = await api('/api/maintenance',{operation:op,dry_run:m_dry.checked});
  mout.textContent = res.message || JSON.stringify(res,null,2);
  loadAll();
}
async function delEntry(id){ await api('/api/delete',{video_id:id,delete_files:true}); loadAll(); }
async function loadAll(){
  const items = await api('/api/history');
  hist.innerHTML = items.slice(0,100).map(i=>`<tr><td>${i.title}</td><td>${i.media_kind}</td><td>${i.status}</td><td><button onclick="delEntry('${i.video_id}')">Delete</button></td></tr>`).join('');
}
setInterval(async()=>{ const st = await api('/api/status'); if(st.active || st.output) status.textContent = (st.message||'') + '\n' + (st.output||''); }, 1000);
loadAll();
</script>
</body></html>"#;

pub async fn serve_web_ui(
    backend: Arc<NativeRustBackend>,
    port: u16,
    open_browser: bool,
) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let actual_port = listener.local_addr()?.port();
    let url = format!("http://127.0.0.1:{actual_port}");
    println!("\n🦀 ruytdl Native Rust Web GUI running at: {url}");
    println!("Press Ctrl+C to stop the server.\n");

    if open_browser {
        let _ = std::process::Command::new("open").arg(&url).spawn();
    }

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                println!("\n[*] Stopping native web server...");
                break;
            }
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                let b = backend.clone();
                tokio::spawn(async move {
                    let _ = handle_connection(stream, b).await;
                });
            }
        }
    }
    Ok(())
}

async fn handle_connection(mut stream: TcpStream, backend: Arc<NativeRustBackend>) -> Result<()> {
    let mut buf = vec![0u8; 65536];
    let n = stream.read(&mut buf).await?;
    if n == 0 {
        return Ok(());
    }
    let req_str = String::from_utf8_lossy(&buf[..n]);
    let mut lines = req_str.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let raw_path = parts.next().unwrap_or("/");
    let path = raw_path.split('?').next().unwrap_or("/");

    let body_str = req_str.split("\r\n\r\n").nth(1).unwrap_or("{}");
    let payload: Value = serde_json::from_str(body_str).unwrap_or_else(|_| json!({}));

    let (status, content_type, body) = dispatch_request(&backend, method, path, payload).await;
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    Ok(())
}

pub async fn dispatch_request(
    backend: &NativeRustBackend,
    method: &str,
    path: &str,
    payload: Value,
) -> (&'static str, &'static str, String) {
    let client: &dyn BackendClient = backend;
    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => {
            ("200 OK", "text/html; charset=utf-8", INDEX_HTML.to_string())
        }
        ("GET", "/api/history") => json_resp(client.fetch_history().await),
        ("GET", "/api/deleted") => json_resp(client.fetch_deleted().await),
        ("GET", "/api/doctor") => json_resp(client.fetch_doctor().await),
        ("GET", "/api/status") => json_resp(client.fetch_status().await),
        ("GET", "/api/task-history") => json_resp(client.fetch_task_history().await),
        ("GET", "/api/backups") => json_resp(client.fetch_backups().await),
        ("POST", "/api/info") => {
            let url = payload.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let pl = payload.get("playlist").and_then(|v| v.as_bool()).unwrap_or(false);
            json_resp(client.preview_info(url, pl).await)
        }
        ("POST", "/api/download") => {
            let req = DownloadRequest {
                url: payload.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                media_type: payload.get("media_type").and_then(|v| v.as_str()).unwrap_or("audio").to_string(),
                playlist: payload.get("playlist").and_then(|v| v.as_bool()).unwrap_or(false),
                channel: payload.get("channel").and_then(|v| v.as_bool()).unwrap_or(false),
                codec: payload.get("codec").and_then(|v| v.as_str()).unwrap_or("opus").to_string(),
                quality: payload.get("quality").and_then(|v| v.as_str()).unwrap_or("320k").to_string(),
                compact: payload.get("compact").and_then(|v| v.as_bool()).unwrap_or(true),
                output_dir: payload.get("output_dir").and_then(|v| v.as_str()).map(str::to_string),
                po_token: payload.get("po_token").and_then(|v| v.as_str()).map(str::to_string),
                auto_po_token: payload.get("auto_po_token").and_then(|v| v.as_bool()).unwrap_or(false),
                no_musicbrainz: payload.get("no_musicbrainz").and_then(|v| v.as_bool()).unwrap_or(false),
                no_alerts: payload.get("no_alerts").and_then(|v| v.as_bool()).unwrap_or(false),
                sponsorblock: payload.get("sponsorblock").and_then(|v| v.as_bool()).unwrap_or(false),
                dry_run: payload.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(false),
            };
            msg_resp(client.start_download(req).await)
        }
        ("POST", "/api/redownload") => {
            let req = RedownloadRequest {
                video_id: payload.get("video_id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                codec: payload.get("codec").and_then(|v| v.as_str()).map(str::to_string),
                quality: payload.get("quality").and_then(|v| v.as_str()).map(str::to_string),
                dry_run: payload.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(false),
            };
            msg_resp(client.start_redownload(req).await)
        }
        ("POST", "/api/subtitles") => {
            let vid = payload.get("video_id").and_then(|v| v.as_str()).unwrap_or("");
            let lang = payload.get("language").and_then(|v| v.as_str()).unwrap_or("en");
            msg_resp(client.start_subtitles(vid, lang).await)
        }
        ("POST", "/api/artwork") => {
            let vid = payload.get("video_id").and_then(|v| v.as_str()).unwrap_or("");
            let ts = payload.get("timestamp").and_then(|v| v.as_str());
            msg_resp(client.start_artwork(vid, ts).await)
        }
        ("POST", "/api/delete") => {
            let vid = payload.get("video_id").and_then(|v| v.as_str()).unwrap_or("");
            let del = payload.get("delete_files").and_then(|v| v.as_bool()).unwrap_or(true);
            msg_resp(client.delete_entry(vid, del).await)
        }
        ("POST", "/api/maintenance") => {
            let op = payload.get("operation").and_then(|v| v.as_str()).unwrap_or("");
            msg_resp(client.run_maintenance(op, payload.clone()).await)
        }
        ("POST", "/api/cancel") => msg_resp(client.cancel_active().await.map(|_| "Cancelled".to_string())),
        _ => ("404 Not Found", "application/json", json!({"error": "Not found"}).to_string()),
    }
}

fn json_resp<T: serde::Serialize>(res: Result<T>) -> (&'static str, &'static str, String) {
    match res {
        Ok(val) => ("200 OK", "application/json", serde_json::to_string(&val).unwrap_or_else(|_| "{}".into())),
        Err(e) => ("400 Bad Request", "application/json", json!({"error": e.to_string()}).to_string()),
    }
}

fn msg_resp(res: Result<String>) -> (&'static str, &'static str, String) {
    match res {
        Ok(msg) => ("200 OK", "application/json", json!({"message": msg}).to_string()),
        Err(e) => ("400 Bad Request", "application/json", json!({"error": e.to_string()}).to_string()),
    }
}
