# Loopforge Development Guidelines

Internal engineering rules for maintaining Loopforge. Public-facing documentation (`README.md`, release notes, PR descriptions) must remain formal and focused on user functionality without referencing internal development workflows.

## Hard Constraints
1. **Repository isolation**: Work inside this repository only. Do not touch `Ceph-learner/ListenScope` visibility, branches, or files.
2. **Release authorization**: Never create git tags or GitHub Releases without explicit user authorization.
3. **Verification honesty**: Label Linux/SteamOS and CI results strictly as Linux/CI verification. Never claim Windows WASAPI audio capture, DirectML/CUDA GPU inference, or Windows desktop GUI execution is verified until tested on Windows 11 hardware (`RTX 5060 Ti 8 GB VRAM / 16 GB RAM`).
4. **Reproduction tests first**: Before fixing a bug, add a failing `#[test]` marked as the reproduction case, then fix the root cause without weakening existing assertions or frozen benchmarks.
5. **Dual-platform CI gate**: Keep both Linux and Windows CI jobs green (`fmt`, `clippy -D warnings`, `cargo test`, `cargo-deny`, and real `ort` inference tests via `LOOPFORGE_REQUIRE_ORT_TEST=1`) before merging.
6. **Engineering review checklist**: Review every change touching native handles, threads, global state, third-party wrappers, or dependency errors against [docs/ENGINEERING_CHECKLIST.md](docs/ENGINEERING_CHECKLIST.md).
7. **Collaboration log**: Record internal multi-agent or delegated work sessions in [docs/AI_COLLABORATION.md](docs/AI_COLLABORATION.md). Keep raw prompts, session identifiers, and credentials local only.
