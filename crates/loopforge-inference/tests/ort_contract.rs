use std::path::PathBuf;

use loopforge_inference::{
    InferenceError, ManagedSession, ProviderPreference, discover_runtime_library,
    ensure_ort_initialized,
};
use ndarray::Array3;

#[test]
fn missing_runtime_library_returns_actionable_error_without_panic() {
    let fake_path = PathBuf::from("/nonexistent/loopforge/missing_onnxruntime_lib");
    let err = discover_runtime_library(Some(&fake_path), None).unwrap_err();
    match err {
        InferenceError::RuntimeLibraryNotFound {
            expected_name,
            guidance,
            ..
        } => {
            assert!(!expected_name.is_empty());
            assert!(
                guidance.contains("ORT_DYLIB_PATH"),
                "guidance should mention ORT_DYLIB_PATH: {guidance}"
            );
        }
        other => panic!("expected RuntimeLibraryNotFound, got {other:?}"),
    }
}

#[test]
fn real_ort_loads_and_runs_drone_v2_when_runtime_available() {
    let require = std::env::var("LOOPFORGE_REQUIRE_ORT_TEST").as_deref() == Ok("1");
    let has_env =
        std::env::var("ORT_DYLIB_PATH").is_ok() || std::env::var("LOOPFORGE_ORT_DYLIB").is_ok();

    if !has_env {
        assert!(
            !require,
            "LOOPFORGE_REQUIRE_ORT_TEST=1 but ORT_DYLIB_PATH / LOOPFORGE_ORT_DYLIB is unset"
        );
        eprintln!("SKIPPING real_ort_loads_and_runs_drone_v2: ORT_DYLIB_PATH not set");
        return;
    }

    ensure_ort_initialized(None, None).expect("failed to initialize ONNX Runtime from env");

    let model_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models/drone-v2.onnx");
    let mut managed = ManagedSession::load(&model_path, ProviderPreference::Auto, 1)
        .expect("failed to load drone-v2.onnx");
    assert_eq!(managed.owner_thread(), std::thread::current().id());

    let input = Array3::<f32>::zeros((1, 192, 16));
    let tensor = ort::value::TensorRef::from_array_view(&input).unwrap();
    let outputs = managed
        .session_mut()
        .run(ort::inputs!["features" => tensor])
        .expect("drone-v2 inference failed");

    let (shape, values) = outputs["logits"]
        .try_extract_tensor::<f32>()
        .expect("logits should be f32 tensor");
    assert_eq!(shape.as_ref(), &[1, 24]);
    assert_eq!(values.len(), 24);
    assert!(values.iter().all(|v| v.is_finite()));

    let mut cpu_managed = ManagedSession::load(&model_path, ProviderPreference::CpuOnly, 1)
        .expect("failed to load drone-v2.onnx on CPU");
    assert!(cpu_managed.is_using_cpu_fallback());
    assert!(!cpu_managed.fallback_to_cpu().unwrap());
}

#[test]
fn managed_session_is_neither_send_nor_sync() {
    trait AmbiguousIfSend<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfSend<()> for T {}
    impl<T: ?Sized + Send> AmbiguousIfSend<u8> for T {}

    trait AmbiguousIfSync<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfSync<()> for T {}
    impl<T: ?Sized + Sync> AmbiguousIfSync<u8> for T {}

    <ManagedSession as AmbiguousIfSend<_>>::check();
    <ManagedSession as AmbiguousIfSync<_>>::check();
}
