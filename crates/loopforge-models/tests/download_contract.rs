use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use loopforge_models::{
    DRONE_V2_SHA256, DownloadProgress, ModelError, ModelId, ModelStatus, ModelStore, sha256_bytes,
};

fn spawn_range_server(
    payload: Vec<u8>,
    drop_after_first_half: bool,
) -> (String, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let dropped_once = Arc::new(AtomicBool::new(false));
    let saw_range = Arc::new(AtomicBool::new(false));
    let saw_range_ret = Arc::clone(&saw_range);

    let handle = thread::spawn(move || {
        // Serve up to 4 requests (HEAD + GET [+ HEAD + GET]).
        for _ in 0..4 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
                continue;
            }
            let mut range_start: Option<usize> = None;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if line == "\r\n" || line == "\n" {
                    break;
                }
                if let Some(rest) = line.to_ascii_lowercase().strip_prefix("range: bytes=")
                    && let Some(start_str) = rest.trim().split('-').next()
                {
                    range_start = start_str.parse::<usize>().ok();
                }
            }

            if request_line.starts_with("HEAD ") {
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.flush();
                continue;
            }

            if let Some(start) = range_start {
                saw_range_ret.store(true, Ordering::SeqCst);
                let slice = &payload[start.min(payload.len())..];
                let header = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                    slice.len(),
                    start,
                    payload.len().saturating_sub(1),
                    payload.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(slice);
                let _ = stream.flush();
                break;
            }

            if drop_after_first_half && !dropped_once.swap(true, Ordering::SeqCst) {
                let half = payload.len() / 2;
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&payload[..half]);
                let _ = stream.flush();
                drop(stream);
                continue;
            }

            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&payload);
            let _ = stream.flush();
            break;
        }
    });

    (format!("http://{addr}/model.onnx"), saw_range, handle)
}

fn bundled_drone_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models/drone-v2.onnx")
}

#[test]
fn manual_import_verifies_bundled_drone_and_rejects_tampered_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    store.set_offline_mode(true);

    let src = bundled_drone_path();
    let installed = store.import_local_file(ModelId::DroneV2Key, &src).unwrap();
    assert_eq!(installed, store.model_path(ModelId::DroneV2Key));
    assert!(matches!(
        store.status(ModelId::DroneV2Key),
        ModelStatus::Ready { ref sha256, .. } if sha256 == DRONE_V2_SHA256
    ));

    // Tampered copy must fail cleanly and leave the verified file intact.
    let mut bad_bytes = fs::read(&src).unwrap();
    bad_bytes[0] ^= 0xFF;
    let bad_path = dir.path().join("tampered.onnx");
    fs::write(&bad_path, bad_bytes).unwrap();
    let err = store
        .import_local_file(ModelId::DroneV2Key, &bad_path)
        .unwrap_err();
    assert!(matches!(err, ModelError::ChecksumMismatch { .. }));
    assert!(matches!(
        store.status(ModelId::DroneV2Key),
        ModelStatus::Ready { .. }
    ));
}

#[test]
fn real_reqwest_full_download_and_offline_block() {
    let payload: Vec<u8> = (0..12_345_usize).map(|i| (i % 251) as u8).collect();
    let expected = sha256_bytes(&payload);

    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    store.set_hash_override(ModelId::MdxNet2Stem, &expected);

    // Offline mode blocks outbound requests.
    store.set_offline_mode(true);
    let offline_err = store
        .download_with_resume(ModelId::MdxNet2Stem, "http://127.0.0.1:1/never", |_| {})
        .unwrap_err();
    assert!(matches!(offline_err, ModelError::OfflineModeEnabled { .. }));

    // Online full download succeeds with progress events and atomic rename.
    store.set_offline_mode(false);
    let (url, _saw_range, server) = spawn_range_server(payload.clone(), false);
    let mut updates: Vec<DownloadProgress> = Vec::new();
    let path = store
        .download_with_resume(ModelId::MdxNet2Stem, &url, |p| updates.push(p))
        .unwrap();
    server.join().unwrap();

    assert!(path.is_file());
    assert!(!store.part_path(ModelId::MdxNet2Stem).exists());
    assert_eq!(
        updates.last().unwrap().downloaded_bytes,
        payload.len() as u64
    );
    assert!(matches!(
        store.status(ModelId::MdxNet2Stem),
        ModelStatus::Ready { sha256, .. } if sha256 == expected
    ));
}

#[test]
fn real_reqwest_resumes_partial_download_with_http_range() {
    let payload: Vec<u8> = (0..16_384_usize).map(|i| ((i * 7) % 251) as u8).collect();
    let expected = sha256_bytes(&payload);

    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    store.set_hash_override(ModelId::AdtofDrums, &expected);

    let (url, saw_range, server) = spawn_range_server(payload.clone(), true);

    // First attempt drops halfway; `.part` must remain on disk.
    let first = store.download_with_resume(ModelId::AdtofDrums, &url, |_| {});
    assert!(matches!(first, Err(ModelError::DownloadFailed { .. })));
    assert!(store.part_path(ModelId::AdtofDrums).is_file());
    assert!(!store.model_path(ModelId::AdtofDrums).exists());
    assert!(matches!(
        store.status(ModelId::AdtofDrums),
        ModelStatus::PartialDownload { downloaded_bytes } if downloaded_bytes > 0
    ));

    // Second attempt resumes via Range header and completes cleanly.
    let final_path = store
        .download_with_resume(ModelId::AdtofDrums, &url, |_| {})
        .unwrap();
    server.join().unwrap();
    assert!(saw_range.load(Ordering::SeqCst));
    assert_eq!(fs::read(final_path).unwrap(), payload);
}

#[test]
fn corrupted_download_fails_checksum_and_never_promotes_file() {
    let payload: Vec<u8> = vec![42_u8; 4096];
    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    store.set_hash_override(ModelId::MdxNet2Stem, "0".repeat(64));

    let (url, _saw_range, server) = spawn_range_server(payload, false);
    let err = store
        .download_with_resume(ModelId::MdxNet2Stem, &url, |_| {})
        .unwrap_err();
    server.join().unwrap();

    assert!(matches!(err, ModelError::ChecksumMismatch { .. }));
    assert!(!store.model_path(ModelId::MdxNet2Stem).exists());
    assert!(!store.part_path(ModelId::MdxNet2Stem).exists());
}
