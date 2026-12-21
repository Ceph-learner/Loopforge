use egui::{Align, Context, CornerRadius, Layout, ProgressBar, RichText, ScrollArea, Ui, Window};
use loopforge_dsp::KeyDetectorKind;
use loopforge_models::ModelStatus;

use crate::icons::Icon;
use crate::state::{LoopforgeUiState, SourceMode, UiCommand};
use crate::theme::{DesignTokens, ThemeMode, apply_theme};
use crate::widgets::{
    actionable_banner, card_frame, primary_button, secondary_button, status_pill, waveform_view,
};

/// Render the full Loopforge UI frame and return emitted commands.
/// Pure presentation logic: never performs disk I/O, network calls, or inference directly.
pub fn render_root(ui: &mut Ui, state: &mut LoopforgeUiState) -> Vec<UiCommand> {
    let ctx = ui.ctx().clone();
    if state.applied_theme != Some(state.theme) {
        apply_theme(&ctx, state.theme);
        state.applied_theme = Some(state.theme);
    }

    let t = DesignTokens::for_mode(state.theme);
    let mut cmds = Vec::new();

    egui::Panel::top("loopforge_topbar")
        .exact_size(52.0)
        .frame(
            egui::Frame::new()
                .fill(t.bg_panel)
                .stroke(egui::Stroke::new(1.0, t.border))
                .inner_margin(egui::Margin::symmetric(16, 8)),
        )
        .show(ui, |ui| render_top_bar(ui, &t, state, &mut cmds));

    egui::Panel::bottom("loopforge_statusbar")
        .exact_size(28.0)
        .frame(
            egui::Frame::new()
                .fill(t.bg_panel)
                .stroke(egui::Stroke::new(1.0, t.border))
                .inner_margin(egui::Margin::symmetric(16, 4)),
        )
        .show(ui, |ui| render_status_bar(ui, &t, state));

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(t.bg_canvas)
                .inner_margin(egui::Margin::same(16)),
        )
        .show(ui, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                if let Some(banner) = state.banner.clone()
                    && actionable_banner(ui, &t, &banner)
                {
                    cmds.push(UiCommand::DismissBanner);
                }
                if state.banner.is_some() {
                    ui.add_space(t.space_sm);
                }

                render_source_controls(ui, &t, state, &mut cmds);
                ui.add_space(t.space_md);

                ui.columns(2, |cols| {
                    render_waveform_card(&mut cols[0], &t, state, &mut cmds);
                    render_key_card(&mut cols[1], &t, state, &mut cmds);
                });

                ui.add_space(t.space_md);

                ui.columns(2, |cols| {
                    render_stems_card(&mut cols[0], &t, state, &mut cmds);
                    render_midi_card(&mut cols[1], &t, state, &mut cmds);
                });
            });
        });

    if state.show_model_manager {
        render_model_manager_modal(&ctx, &t, state, &mut cmds);
    }

    cmds
}

fn render_top_bar(
    ui: &mut Ui,
    t: &DesignTokens,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    ui.horizontal_centered(|ui| {
        ui.label(
            RichText::new("LOOPFORGE")
                .size(16.0)
                .color(t.text_strong)
                .strong(),
        );
        ui.add_space(6.0);
        status_pill(ui, t, "Practice Audio Studio", t.text_muted, t.bg_elevated);

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let theme_icon = match state.theme {
                ThemeMode::Dark => Icon::Sun,
                ThemeMode::Light => Icon::Moon,
            };
            if ui
                .add(egui::Button::image(theme_icon.image(16.0, t.text_primary)).frame(false))
                .on_hover_text("Toggle Dark / Light theme")
                .clicked()
            {
                cmds.push(UiCommand::ToggleTheme);
            }

            if secondary_button(ui, t, "Models", true).clicked() {
                state.show_model_manager = !state.show_model_manager;
            }

            let offline_label = if state.offline_mode {
                "Offline: ON"
            } else {
                "Offline: OFF"
            };
            let offline_fg = if state.offline_mode {
                t.warn
            } else {
                t.text_muted
            };
            let offline_btn =
                egui::Button::new(RichText::new(offline_label).size(12.0).color(offline_fg))
                    .fill(t.bg_elevated)
                    .stroke(egui::Stroke::new(
                        1.0,
                        if state.offline_mode { t.warn } else { t.border },
                    ))
                    .corner_radius(CornerRadius::same(t.radius_sm));
            if ui
                .add(offline_btn)
                .on_hover_text(
                    "Block all outbound model downloads while keeping local import active",
                )
                .clicked()
            {
                cmds.push(UiCommand::ToggleOfflineMode);
            }
        });
    });
}

fn render_source_controls(
    ui: &mut Ui,
    t: &DesignTokens,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    card_frame(t).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Source").color(t.text_muted).strong());
            egui::ComboBox::from_id_salt("source_mode_combo")
                .selected_text(match state.source_mode {
                    SourceMode::OfflineFile => "Local Audio File",
                    SourceMode::SystemDefaultLoopback => "Windows Default Loopback",
                    SourceMode::ProcessLoopback => "Windows Process Loopback",
                    SourceMode::SimulatedTestTone => "Simulated Sine Tone",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut state.source_mode,
                        SourceMode::OfflineFile,
                        "Local Audio File",
                    );
                    ui.selectable_value(
                        &mut state.source_mode,
                        SourceMode::SystemDefaultLoopback,
                        "Windows Default Loopback",
                    );
                    ui.selectable_value(
                        &mut state.source_mode,
                        SourceMode::ProcessLoopback,
                        "Windows Process Loopback",
                    );
                    ui.selectable_value(
                        &mut state.source_mode,
                        SourceMode::SimulatedTestTone,
                        "Simulated Sine Tone",
                    );
                });

            if state.source_mode == SourceMode::ProcessLoopback {
                let selected_text = state
                    .selected_pid
                    .and_then(|pid| state.processes.iter().find(|p| p.pid == pid))
                    .map(|p| format!("{} ({})", p.name, p.pid))
                    .unwrap_or_else(|| "Select process...".to_string());
                egui::ComboBox::from_id_salt("proc_combo")
                    .selected_text(selected_text)
                    .show_ui(ui, |ui| {
                        for proc_info in &state.processes {
                            ui.selectable_value(
                                &mut state.selected_pid,
                                Some(proc_info.pid),
                                format!("{} ({})", proc_info.name, proc_info.pid),
                            );
                        }
                    });
                if ui
                    .add(
                        egui::Button::image(Icon::RefreshCw.image(14.0, t.text_primary))
                            .frame(false),
                    )
                    .on_hover_text("Refresh running processes")
                    .clicked()
                {
                    cmds.push(UiCommand::RefreshProcesses);
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let busy = state.busy_label.is_some();
                match state.source_mode {
                    SourceMode::OfflineFile => {
                        if primary_button(
                            ui,
                            t,
                            "Import Audio File...",
                            !busy && !state.is_capturing,
                        )
                        .clicked()
                        {
                            cmds.push(UiCommand::OpenAudioFile);
                        }
                    }
                    _ => {
                        if state.is_capturing {
                            let stop_btn = egui::Button::new(
                                RichText::new("Stop Capture")
                                    .color(egui::Color32::WHITE)
                                    .strong(),
                            )
                            .fill(t.danger)
                            .corner_radius(CornerRadius::same(t.radius_md));
                            if ui.add(stop_btn).clicked() {
                                cmds.push(UiCommand::StopCapture);
                            }
                        } else if primary_button(ui, t, "Start Capture", !busy).clicked() {
                            cmds.push(UiCommand::StartCapture);
                        }
                    }
                }
            });
        });
    });
}

fn render_waveform_card(
    ui: &mut Ui,
    t: &DesignTokens,
    state: &LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    card_frame(t).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Audio & Waveform")
                    .size(16.0)
                    .color(t.text_strong)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can_export = state.audio_label.is_some() && !state.is_capturing;
                if secondary_button(ui, t, "Export WAV", can_export).clicked() {
                    cmds.push(UiCommand::ExportRawWav);
                }
            });
        });
        ui.add_space(t.space_xs);

        let meta = match (&state.audio_label, state.sample_rate, state.channels) {
            (Some(label), Some(sr), Some(ch)) => {
                format!(
                    "{label}  •  {:.2} s  •  {sr} Hz  •  {ch} ch",
                    state.duration_secs
                )
            }
            _ => "No audio loaded yet (WAV, MP3, FLAC, OGG, AAC supported; WMA unsupported)"
                .to_string(),
        };
        ui.label(RichText::new(meta).size(12.0).color(t.text_muted));
        ui.add_space(t.space_sm);
        waveform_view(
            ui,
            t,
            &state.waveform_peaks,
            state.live_peak,
            state.is_capturing,
        );
    });
}

fn render_key_card(
    ui: &mut Ui,
    t: &DesignTokens,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    card_frame(t).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Key & Tonic").size(16.0).color(t.text_strong).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can_run = state.audio_label.is_some() && !state.is_capturing && state.busy_label.is_none();
                if secondary_button(ui, t, "Detect Key", can_run).clicked() {
                    cmds.push(UiCommand::RunKeyDetection);
                }
            });
        });
        ui.add_space(t.space_xs);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Model").size(12.0).color(t.text_muted));
            egui::ComboBox::from_id_salt("key_model_combo")
                .selected_text(state.key_detector_kind.display_name())
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut state.key_detector_kind,
                        KeyDetectorKind::DroneV2,
                        KeyDetectorKind::DroneV2.display_name(),
                    );
                    ui.selectable_value(
                        &mut state.key_detector_kind,
                        KeyDetectorKind::SheetSage2Refined,
                        KeyDetectorKind::SheetSage2Refined.display_name(),
                    );
                });
        });
        ui.add_space(t.space_sm);

        if let Some(res) = &state.key_result {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(res.primary.display_name())
                        .size(28.0)
                        .color(t.text_strong)
                        .strong(),
                );
                ui.add_space(t.space_md);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!("Camelot {}", res.primary.camelot_code()))
                            .size(16.0)
                            .color(t.accent)
                            .strong(),
                    );
                    ui.label(
                        RichText::new(format!("Relative: {}", res.primary.relative().display_name()))
                            .size(12.0)
                            .color(t.text_muted),
                    );
                });
            });
            ui.add_space(t.space_xs);
            ui.add(
                ProgressBar::new(res.confidence.clamp(0.0, 1.0))
                    .text(format!("Score {:.1}%  •  {:.0} ms", res.confidence * 100.0, res.elapsed_ms)),
            );
            ui.add_space(t.space_xs);
            ui.horizontal_wrapped(|ui| {
                for (cand, score) in &res.top_candidates {
                    status_pill(
                        ui,
                        t,
                        &format!("{} {:.0}%", cand.display_name(), score * 100.0),
                        t.text_primary,
                        t.bg_elevated,
                    );
                }
            });
        } else {
            ui.label(
                RichText::new("—")
                    .size(28.0)
                    .color(t.text_muted)
                    .strong(),
            );
            ui.label(
                RichText::new("Load audio and click Detect Key to identify the tonic and relative major/minor.")
                    .size(12.0)
                    .color(t.text_muted),
            );
        }
    });
}

fn render_stems_card(
    ui: &mut Ui,
    t: &DesignTokens,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    card_frame(t).show(ui, |ui| {
        ui.label(
            RichText::new("2-Stem Separation")
                .size(16.0)
                .color(t.text_strong)
                .strong(),
        );
        ui.label(
            RichText::new(
                "6-second chunked MDX-Net ONNX pipeline (Vocals / Instrumental, WAV export only).",
            )
            .size(12.0)
            .color(t.text_muted),
        );
        ui.add_space(t.space_sm);
        ui.horizontal(|ui| {
            ui.checkbox(&mut state.export_vocals, "Vocals");
            ui.checkbox(&mut state.export_instrumental, "Instrumental");
        });
        ui.add_space(t.space_sm);
        ui.horizontal(|ui| {
            let can_run =
                state.audio_label.is_some() && !state.is_capturing && state.busy_label.is_none();
            if secondary_button(ui, t, "Separate Stems", can_run).clicked() {
                cmds.push(UiCommand::RunStemSeparation);
            }
            if secondary_button(
                ui,
                t,
                "Export Selected WAV",
                state.has_stems && (state.export_vocals || state.export_instrumental),
            )
            .clicked()
            {
                cmds.push(UiCommand::ExportSelectedStems);
            }
        });
    });
}

fn render_midi_card(
    ui: &mut Ui,
    t: &DesignTokens,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    card_frame(t).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Drums & Bass MIDI")
                    .size(16.0)
                    .color(t.text_strong)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    egui::DragValue::new(&mut state.bpm)
                        .range(40.0..=240.0)
                        .suffix(" BPM"),
                );
                ui.label(RichText::new("Tempo").size(12.0).color(t.text_muted));
            });
        });
        ui.label(
            RichText::new(
                "Drums: ADTOF 5-class (CC BY-NC-SA 4.0)  •  Bass: pure-Rust pYIN + Viterbi",
            )
            .size(12.0)
            .color(t.text_muted),
        );
        ui.add_space(t.space_sm);
        let can_run =
            state.audio_label.is_some() && !state.is_capturing && state.busy_label.is_none();
        ui.horizontal(|ui| {
            if secondary_button(ui, t, "Transcribe Drums", can_run).clicked() {
                cmds.push(UiCommand::RunDrumTranscription);
            }
            if secondary_button(ui, t, "Export Drums .mid", state.drum_hit_count.is_some())
                .clicked()
            {
                cmds.push(UiCommand::ExportDrumsMidi);
            }
            if let Some(count) = state.drum_hit_count {
                ui.label(
                    RichText::new(format!("{count} hits"))
                        .size(12.0)
                        .color(t.text_muted),
                );
            }
        });
        ui.horizontal(|ui| {
            if secondary_button(ui, t, "Transcribe Bass", can_run).clicked() {
                cmds.push(UiCommand::RunBassTranscription);
            }
            if secondary_button(ui, t, "Export Bass .mid", state.bass_note_count.is_some())
                .clicked()
            {
                cmds.push(UiCommand::ExportBassMidi);
            }
            if let Some(count) = state.bass_note_count {
                ui.label(
                    RichText::new(format!("{count} notes"))
                        .size(12.0)
                        .color(t.text_muted),
                );
            }
        });
    });
}

fn render_model_manager_modal(
    ctx: &Context,
    t: &DesignTokens,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    let mut open = state.show_model_manager;
    Window::new("Model Manager")
        .open(&mut open)
        .resizable(true)
        .default_width(680.0)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(format!("Fixed storage directory: {}", state.models_dir.display()))
                    .monospace()
                    .size(12.0)
                    .color(t.text_muted),
            );
            ui.label(
                RichText::new("All models are validated strictly by SHA-256 regardless of download source or manual file import.")
                    .size(12.0)
                    .color(t.text_muted),
            );
            ui.add_space(t.space_sm);

            for row in &state.model_rows {
                card_frame(t).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&row.display_name).color(t.text_strong).strong());
                        let (lic_fg, lic_bg) = if row.commercial_use_allowed {
                            (t.ok, t.ok.gamma_multiply(0.14))
                        } else {
                            (t.warn, t.warn.gamma_multiply(0.14))
                        };
                        status_pill(ui, t, &row.license_name, lic_fg, lic_bg);
                    });
                    ui.label(RichText::new(&row.role).size(12.0).color(t.text_muted));
                    let hash_text = row
                        .expected_sha256_prefix
                        .as_deref()
                        .map(|h| format!("SHA-256: {h}…"))
                        .unwrap_or_else(|| "SHA-256: pending checkpoint pin".to_string());
                    let status_text = match &row.status {
                        ModelStatus::Ready { .. } => ("Verified Ready", t.ok),
                        ModelStatus::PartialDownload { downloaded_bytes } => {
                            let _ = downloaded_bytes;
                            ("Partial (.part saved)", t.warn)
                        }
                        ModelStatus::Corrupted { .. } => ("Checksum Failed", t.danger),
                        ModelStatus::NotInstalled => ("Not Installed", t.text_muted),
                        ModelStatus::UnconfiguredSlot => ("Optional Slot", t.text_muted),
                    };
                    ui.horizontal(|ui| {
                        status_pill(ui, t, status_text.0, status_text.1, status_text.1.gamma_multiply(0.14));
                        ui.label(RichText::new(hash_text).monospace().size(11.0).color(t.text_muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let can_import = row.expected_sha256_prefix.is_some();
                            if secondary_button(ui, t, "Import Local File...", can_import).clicked() {
                                cmds.push(UiCommand::ImportModelFile(row.id));
                            }
                            let can_download = !state.offline_mode && row.has_download_url && can_import;
                            if secondary_button(ui, t, "Download", can_download)
                                .on_disabled_hover_text(if state.offline_mode {
                                    "Offline Mode is enabled"
                                } else {
                                    "No pinned automatic download URL configured yet"
                                })
                                .clicked()
                            {
                                cmds.push(UiCommand::DownloadModel(row.id));
                            }
                        });
                    });
                    if let Some(prog) = row.active_progress {
                        let frac = prog
                            .total_bytes
                            .filter(|&tot| tot > 0)
                            .map(|tot| prog.downloaded_bytes as f32 / tot as f32)
                            .unwrap_or(0.0);
                        ui.add(ProgressBar::new(frac.clamp(0.0, 1.0)).show_percentage());
                    }
                });
                ui.add_space(t.space_xs);
            }
        });
    state.show_model_manager = open;
}

fn render_status_bar(ui: &mut Ui, t: &DesignTokens, state: &LoopforgeUiState) {
    ui.horizontal_centered(|ui| {
        let dot_color = if state.runtime_available {
            t.ok
        } else {
            t.warn
        };
        status_pill(
            ui,
            t,
            &state.runtime_summary,
            dot_color,
            dot_color.gamma_multiply(0.14),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(busy) = &state.busy_label {
                ui.spinner();
                ui.label(RichText::new(busy).size(11.0).color(t.accent));
            } else {
                ui.label(
                    RichText::new("Idle • Local Only")
                        .size(11.0)
                        .color(t.text_muted),
                );
            }
        });
    });
}
