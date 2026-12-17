use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use helix_core::events::EventSink;
use helix_core::tts::{
    available_kokoro_voices, load_voice_embedding_from_npz, parse_npy_f32,
    phonemes_to_kokoro_tokens, split_text_for_tts, KokoroTtsManager, KOKORO_MODEL_FILES,
};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn temp_tts_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "helix-tts-test-{}-{}",
        label,
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn build_npy_v1_f32(values: &[f32]) -> Vec<u8> {
    let header = format!(
        "{{'descr': '<f4', 'fortran_order': False, 'shape': ({},), }}\n",
        values.len()
    );
    let mut header_bytes = header.into_bytes();
    while (10 + header_bytes.len()) % 16 != 0 {
        header_bytes.insert(header_bytes.len() - 1, b' ');
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"\x93NUMPY");
    out.push(1); // major
    out.push(0); // minor
    out.extend_from_slice(&(header_bytes.len() as u16).to_le_bytes());
    out.extend_from_slice(&header_bytes);
    for &v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

struct RecordingSink {
    events: std::sync::Mutex<Vec<(String, Value)>>,
}

impl RecordingSink {
    fn new() -> Self {
        Self {
            events: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: &str, payload: Value) {
        if let Ok(mut g) = self.events.lock() {
            g.push((event.to_string(), payload));
        }
    }
}

#[test]
fn kokoro_phoneme_tokenization_and_chunking() {
    let ids = phonemes_to_kokoro_tokens("həˈloʊ, wɜːld!");
    assert!(!ids.is_empty());
    assert!(ids.contains(&50)); // 'h'
    assert!(ids.contains(&156)); // 'ˈ'
    assert!(ids.contains(&5)); // '!'

    let long = "First sentence is here. Second sentence is also here. Third sentence wraps it up.";
    let chunks = split_text_for_tts(long, 45);
    assert!(chunks.len() >= 2);
    assert!(chunks.iter().all(|c| c.len() <= 60));

    let voices = available_kokoro_voices();
    assert!(voices.iter().any(|v| v.id == "af_heart"));
    assert!(voices.iter().any(|v| v.id == "bm_george"));
}

#[test]
fn npy_and_npz_voice_embedding_loader_reads_float32_vectors() {
    let sample_vec = vec![0.25f32, -0.5f32, 1.0f32, 0.0f32];
    let npy = build_npy_v1_f32(&sample_vec);
    let parsed = parse_npy_f32(&npy).expect("parse npy");
    assert_eq!(parsed, sample_vec);

    let dir = temp_tts_dir("npz");
    let npz_path = dir.join("voices-v1.0.bin");
    {
        let file = std::fs::File::create(&npz_path).expect("create npz");
        let mut zw = zip::ZipWriter::new(file);
        zw.start_file("af_heart.npy", zip::write::SimpleFileOptions::default())
            .expect("start file");
        zw.write_all(&npy).expect("write npy");
        zw.finish().expect("finish zip");
    }

    let loaded = load_voice_embedding_from_npz(&npz_path, "af_heart").expect("load voice");
    assert_eq!(loaded, sample_vec);
    assert!(load_voice_embedding_from_npz(&npz_path, "missing_voice").is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn kokoro_manager_downloads_emits_progress_and_deletes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                let body = b"mock-kokoro-model-bytes";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.write_all(body).await;
            });
        }
    });

    let dir = temp_tts_dir("download");
    let mgr = KokoroTtsManager::with_base_url(dir.clone(), format!("http://{}", addr));
    let sink = Arc::new(RecordingSink::new());

    let initial = mgr.get_status().await;
    assert!(!initial.installed);

    let after_dl = mgr.download_model(sink.clone()).await.expect("download");
    assert!(after_dl.installed);
    for spec in KOKORO_MODEL_FILES {
        assert!(mgr.model_dir().join(spec.filename).is_file());
    }
    let events = sink.events.lock().unwrap().clone();
    assert!(events
        .iter()
        .any(|(name, payload)| name == "voice-tts-progress"
            && payload.get("status").and_then(|v| v.as_str()) == Some("ready")));

    let after_del = mgr.delete_model().await.expect("delete");
    assert!(!after_del.installed);

    let _ = std::fs::remove_dir_all(&dir);
}
