use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use loopforge_models::{
    DRONE_V2_SHA256, DownloadCandidate, DownloadControl, DownloadProgress, DownloadSourcePolicy,
    ModelError, ModelId, ModelStatus, ModelStore, SlowSourcePolicy, is_cargo_target_dir,
    migrate_legacy_data_between, model_spec, resolve_default_data_dir_from,
    resolve_default_export_dir_from, sha256_bytes, url_host_label,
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

fn spawn_no_content_length_head_server(
    payload: Vec<u8>,
) -> (
    String,
    Arc<std::sync::atomic::AtomicUsize>,
    Arc<AtomicBool>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(false).unwrap();
    let addr = listener.local_addr().unwrap();
    let get_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let get_count_ret = Arc::clone(&get_count);
    let saw_range = Arc::new(AtomicBool::new(false));
    let saw_range_ret = Arc::clone(&saw_range);
    let done = Arc::new(AtomicBool::new(false));

    let handle = thread::spawn(move || {
        // Set a brief read/accept timeout via a loop of incoming connections stopped by done flag.
        let _ = listener.set_nonblocking(true);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !done.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(std::time::Duration::from_millis(10));
                continue;
            };
            let _ = stream.set_nonblocking(false);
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
                let header = "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.flush();
                continue;
            }

            get_count.fetch_add(1, Ordering::SeqCst);
            if let Some(start) = range_start {
                saw_range.store(true, Ordering::SeqCst);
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
                done.store(true, Ordering::SeqCst);
                break;
            }

            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&payload);
            let _ = stream.flush();
            done.store(true, Ordering::SeqCst);
            break;
        }
    });

    (
        format!("http://{addr}/model.onnx"),
        get_count_ret,
        saw_range_ret,
        handle,
    )
}

#[test]
fn resume_without_content_length_verifies_complete_part_with_zero_get_requests() {
    let payload: Vec<u8> = (0..8_192_usize).map(|i| ((i * 13) % 251) as u8).collect();
    let expected = sha256_bytes(&payload);

    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    // Use SheetSage2RefinedKey so spec.expected_bytes (2.77 GB) does not match payload.len()
    store.set_hash_override(ModelId::SheetSage2RefinedKey, &expected);
    fs::write(store.part_path(ModelId::SheetSage2RefinedKey), &payload).unwrap();

    let (url, get_count, _saw_range, server) = spawn_no_content_length_head_server(payload.clone());
    let mut updates = Vec::new();
    let final_path = store
        .download_with_resume(ModelId::SheetSage2RefinedKey, &url, |p| updates.push(p))
        .unwrap();
    // Note: on the fixed path no GET arrives, so server stops at its deadline; check result first.
    assert_eq!(get_count.load(Ordering::SeqCst), 0);
    assert_eq!(fs::read(&final_path).unwrap(), payload);
    assert!(!store.part_path(ModelId::SheetSage2RefinedKey).exists());
    assert_eq!(
        updates.last().unwrap().downloaded_bytes,
        payload.len() as u64
    );
    drop(server);
}

#[test]
fn resume_without_content_length_preserves_incomplete_part_and_uses_range() {
    let payload: Vec<u8> = (0..8_192_usize).map(|i| ((i * 17) % 251) as u8).collect();
    let expected = sha256_bytes(&payload);

    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    store.set_hash_override(ModelId::SheetSage2RefinedKey, &expected);
    let half = payload.len() / 2;
    fs::write(
        store.part_path(ModelId::SheetSage2RefinedKey),
        &payload[..half],
    )
    .unwrap();

    let (url, get_count, saw_range, server) = spawn_no_content_length_head_server(payload.clone());
    let final_path = store
        .download_with_resume(ModelId::SheetSage2RefinedKey, &url, |_| {})
        .unwrap();
    server.join().unwrap();

    assert_eq!(get_count.load(Ordering::SeqCst), 1);
    assert!(saw_range.load(Ordering::SeqCst));
    assert_eq!(fs::read(&final_path).unwrap(), payload);
}

#[test]
fn failed_connect_reports_has_partial_false() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    store.set_hash_override(ModelId::MdxNet2Stem, "a".repeat(64));

    let err = store
        .download_with_resume(
            ModelId::MdxNet2Stem,
            "http://127.0.0.1:1/unreachable",
            |_| {},
        )
        .unwrap_err();
    assert!(
        matches!(
            err,
            ModelError::DownloadFailed {
                has_partial: false,
                ..
            }
        ),
        "expected has_partial: false when zero bytes were written, got {err:?}"
    );
}

fn spawn_chunked_range_server(
    payload: Vec<u8>,
    chunk_size: usize,
    chunk_delay: Duration,
    max_connections: usize,
) -> (String, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let _ = listener.set_nonblocking(true);
    let addr = listener.local_addr().unwrap();
    let saw_range = Arc::new(AtomicBool::new(false));
    let saw_range_ret = Arc::clone(&saw_range);

    let handle = thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut served = 0_usize;
        while served < max_connections && std::time::Instant::now() < deadline {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(10));
                continue;
            };
            served += 1;
            let _ = stream.set_nonblocking(false);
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

            let (status_line, slice, extra_header) = if let Some(start) = range_start {
                saw_range.store(true, Ordering::SeqCst);
                let s = &payload[start.min(payload.len())..];
                (
                    "HTTP/1.1 206 Partial Content",
                    s,
                    format!(
                        "Content-Range: bytes {}-{}/{}\r\n",
                        start,
                        payload.len().saturating_sub(1),
                        payload.len()
                    ),
                )
            } else {
                ("HTTP/1.1 200 OK", payload.as_slice(), String::new())
            };
            let header = format!(
                "{status_line}\r\nContent-Length: {}\r\n{extra_header}Accept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                slice.len()
            );
            if stream.write_all(header.as_bytes()).is_err() {
                continue;
            }
            for chunk in slice.chunks(chunk_size.max(1)) {
                if stream.write_all(chunk).is_err() {
                    break;
                }
                let _ = stream.flush();
                if !chunk_delay.is_zero() {
                    thread::sleep(chunk_delay);
                }
            }
        }
    });

    (format!("http://{addr}/model.onnx"), saw_range_ret, handle)
}

#[test]
fn pause_preserves_part_file_and_resumes_via_range_to_verified_sha256() {
    let payload: Vec<u8> = (0..32_768_usize).map(|i| ((i * 31) % 251) as u8).collect();
    let expected = sha256_bytes(&payload);

    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    store.set_hash_override(ModelId::HtDemucs6s, &expected);

    let (url, saw_range, server) =
        spawn_chunked_range_server(payload.clone(), 4_096, Duration::from_millis(30), 4);
    let cand = [DownloadCandidate {
        url,
        bypass_proxy: true,
        reject_hf_origin_redirect: false,
    }];

    let ctrl_pause = DownloadControl::new();
    let err = store
        .download_with_candidates(
            ModelId::HtDemucs6s,
            &cand,
            &ctrl_pause,
            SlowSourcePolicy::default(),
            |p| {
                if p.downloaded_bytes > 0 {
                    ctrl_pause.request_pause();
                }
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, ModelError::DownloadPaused { downloaded_bytes, .. } if downloaded_bytes > 0),
        "expected DownloadPaused with >0 bytes, got {err:?}"
    );
    assert!(store.part_path(ModelId::HtDemucs6s).is_file());
    assert!(!store.model_path(ModelId::HtDemucs6s).exists());

    let ctrl_resume = DownloadControl::new();
    let final_path = store
        .download_with_candidates(
            ModelId::HtDemucs6s,
            &cand,
            &ctrl_resume,
            SlowSourcePolicy::default(),
            |_| {},
        )
        .unwrap();
    let _ = server.join();
    assert!(saw_range.load(Ordering::SeqCst));
    assert_eq!(fs::read(final_path).unwrap(), payload);
}

#[test]
fn mirror_failover_switches_on_unreachable_first_candidate_and_completes() {
    let payload: Vec<u8> = (0..12_000_usize).map(|i| ((i * 3) % 251) as u8).collect();
    let expected = sha256_bytes(&payload);

    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    store.set_hash_override(ModelId::MdxNet2Stem, &expected);

    let (good_url, _saw_range, server) =
        spawn_chunked_range_server(payload.clone(), 12_000, Duration::ZERO, 2);
    let candidates = [
        DownloadCandidate {
            url: "http://127.0.0.1:1/unreachable.onnx".to_string(),
            bypass_proxy: true,
            reject_hf_origin_redirect: false,
        },
        DownloadCandidate {
            url: good_url.clone(),
            bypass_proxy: true,
            reject_hf_origin_redirect: false,
        },
    ];

    let mut seen_hosts = Vec::new();
    let final_path = store
        .download_with_candidates(
            ModelId::MdxNet2Stem,
            &candidates,
            &DownloadControl::new(),
            SlowSourcePolicy::default(),
            |p| {
                if let Some(h) = p.active_host {
                    seen_hosts.push(h);
                }
            },
        )
        .unwrap();
    let _ = server.join();
    assert_eq!(fs::read(final_path).unwrap(), payload);
    assert!(seen_hosts.contains(&url_host_label(&good_url)));
}

#[test]
fn slow_mirror_watchdog_auto_switches_and_resumes_via_range() {
    let payload: Vec<u8> = (0..24_576_usize).map(|i| ((i * 19) % 251) as u8).collect();
    let expected = sha256_bytes(&payload);

    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    store.set_hash_override(ModelId::AdtofDrums, &expected);

    let (slow_url, _slow_range, slow_server) =
        spawn_chunked_range_server(payload.clone(), 2_048, Duration::from_millis(120), 2);
    let (fast_url, fast_saw_range, fast_server) =
        spawn_chunked_range_server(payload.clone(), 24_576, Duration::ZERO, 2);
    let candidates = [
        DownloadCandidate {
            url: slow_url,
            bypass_proxy: true,
            reject_hf_origin_redirect: false,
        },
        DownloadCandidate {
            url: fast_url,
            bypass_proxy: true,
            reject_hf_origin_redirect: false,
        },
    ];
    let policy = SlowSourcePolicy {
        grace_period: Duration::from_millis(260),
        window: Duration::from_millis(260),
        min_bytes_per_sec: 512 * 1024,
    };

    let final_path = store
        .download_with_candidates(
            ModelId::AdtofDrums,
            &candidates,
            &DownloadControl::new(),
            policy,
            |_| {},
        )
        .unwrap();
    drop(slow_server);
    let _ = fast_server.join();
    assert!(fast_saw_range.load(Ordering::SeqCst));
    assert_eq!(fs::read(final_path).unwrap(), payload);
}

#[test]
fn manual_switch_source_flag_switches_candidate_and_resumes_via_range() {
    let payload: Vec<u8> = (0..32_768_usize).map(|i| ((i * 43) % 251) as u8).collect();
    let expected = sha256_bytes(&payload);

    let dir = tempfile::tempdir().unwrap();
    let mut store = ModelStore::with_root(dir.path().to_path_buf()).unwrap();
    store.set_hash_override(ModelId::MdxNet2Stem, &expected);

    let (first_url, _first_range, first_server) =
        spawn_chunked_range_server(payload.clone(), 4_096, Duration::from_millis(30), 2);
    let (second_url, second_saw_range, second_server) =
        spawn_chunked_range_server(payload.clone(), 32_768, Duration::ZERO, 2);
    let candidates = [
        DownloadCandidate {
            url: first_url,
            bypass_proxy: true,
            reject_hf_origin_redirect: false,
        },
        DownloadCandidate {
            url: second_url,
            bypass_proxy: true,
            reject_hf_origin_redirect: false,
        },
    ];

    let ctrl = DownloadControl::new();
    let switched_once = AtomicBool::new(false);
    let final_path = store
        .download_with_candidates(
            ModelId::MdxNet2Stem,
            &candidates,
            &ctrl,
            SlowSourcePolicy::default(),
            |p| {
                if p.downloaded_bytes > 0 && !switched_once.swap(true, Ordering::SeqCst) {
                    ctrl.request_switch_source();
                }
            },
        )
        .unwrap();
    drop(first_server);
    let _ = second_server.join();
    assert!(second_saw_range.load(Ordering::SeqCst));
    assert_eq!(fs::read(final_path).unwrap(), payload);
}

#[test]
fn candidate_source_ordering_and_host_label_contract() {
    let mdx = model_spec(ModelId::MdxNet2Stem);
    let mirror_first = mdx.candidate_sources(DownloadSourcePolicy::Auto);
    assert!(mirror_first[0].bypass_proxy);
    assert_eq!(url_host_label(&mirror_first[0].url), "gh-proxy.com");

    let official_first = mdx.candidate_sources(DownloadSourcePolicy::OfficialFirst);
    assert!(!official_first[0].bypass_proxy);
    assert_eq!(url_host_label(&official_first[0].url), "github.com");

    let ht6 = model_spec(ModelId::HtDemucs6s);
    let ht6_auto = ht6.candidate_sources(DownloadSourcePolicy::MirrorFirst);
    assert!(ht6_auto[0].bypass_proxy);
    assert!(ht6_auto[0].reject_hf_origin_redirect);
    assert_eq!(url_host_label(&ht6_auto[0].url), "hf-mirror.com");
}

#[test]
fn resolve_default_data_and_export_dirs_prefer_colocated_and_skip_cargo_target() {
    let root = tempfile::tempdir().unwrap();
    let app_dir = root.path().join("Loopforge");
    fs::create_dir_all(&app_dir).unwrap();
    let exe_path = app_dir.join("Loopforge.exe");
    let fallback = root.path().join("AppDataLocal");
    let env_dir = root.path().join("CustomEnv");

    // Env override wins.
    assert_eq!(
        resolve_default_data_dir_from(Some(&env_dir), Some(&exe_path), Some(&fallback)).unwrap(),
        env_dir
    );

    // Writable executable folder selects `<exe_dir>/data`.
    assert_eq!(
        resolve_default_data_dir_from(None, Some(&exe_path), Some(&fallback)).unwrap(),
        app_dir.join("data")
    );

    // Cargo target dir falls back to per-user dir.
    let cargo_exe = root.path().join("target/debug/deps/loopforge_test");
    assert!(is_cargo_target_dir(cargo_exe.parent().unwrap()));
    assert_eq!(
        resolve_default_data_dir_from(None, Some(&cargo_exe), Some(&fallback)).unwrap(),
        fallback
    );

    // Export dir prefers loaded audio file parent, else `<exe_dir>/output`.
    let music_dir = root.path().join("Music");
    fs::create_dir_all(&music_dir).unwrap();
    let track = music_dir.join("song.mp3");
    assert_eq!(
        resolve_default_export_dir_from(Some(&track), Some(&exe_path), &fallback),
        music_dir
    );
    assert_eq!(
        resolve_default_export_dir_from(None, Some(&exe_path), &fallback),
        app_dir.join("output")
    );
}

#[test]
fn migrate_legacy_data_moves_known_models_and_leaves_unknown_files_alone() {
    let root = tempfile::tempdir().unwrap();
    let legacy = root.path().join("legacy");
    let target = root.path().join("portable_data");
    fs::create_dir_all(legacy.join("models")).unwrap();
    fs::create_dir_all(target.join("models")).unwrap();

    // Place bundled drone-v2 in BOTH legacy and target (valid SHA-256) -> legacy duplicate removed.
    let drone_bytes = fs::read(bundled_drone_path()).unwrap();
    fs::write(legacy.join("models/drone-v2.onnx"), &drone_bytes).unwrap();
    fs::write(target.join("models/drone-v2.onnx"), &drone_bytes).unwrap();

    // Place a partial download and preferences.json in legacy -> moved to target.
    fs::write(
        legacy.join("models/htdemucs_6s_fp16weights.onnx.part"),
        b"partial-bytes",
    )
    .unwrap();
    fs::write(legacy.join("preferences.json"), r#"{"bpm":140.0}"#).unwrap();

    // Place an unrelated file -> must stay untouched.
    fs::write(legacy.join("models/unrelated.txt"), b"keep-me").unwrap();

    let report = migrate_legacy_data_between(&legacy, &target);
    assert_eq!(report.removed_duplicates, 1);
    assert_eq!(report.moved_models, 1);
    assert!(report.moved_prefs);
    assert!(!legacy.join("models/drone-v2.onnx").exists());
    assert!(target.join("models/drone-v2.onnx").is_file());
    assert!(
        target
            .join("models/htdemucs_6s_fp16weights.onnx.part")
            .is_file()
    );
    assert!(target.join("preferences.json").is_file());
    assert!(legacy.join("models/unrelated.txt").is_file());
}
