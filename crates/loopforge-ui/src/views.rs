use egui::{Align, Context, CornerRadius, Layout, ProgressBar, RichText, ScrollArea, Ui, Window};
use loopforge_audio::{AudioProcessInfo, filter_processes};
use loopforge_dsp::{KeyDetectorKind, SeparationModelKind};
use loopforge_models::{ModelId, ModelStatus};

use crate::i18n::{Language, UiText, text_for};
use crate::icons::{Icon, brand_mark_image};
use crate::state::{ActionBanner, BannerKind, LoopforgeUiState, SourceMode, UiCommand};
use crate::theme::{DesignTokens, ThemeMode, apply_theme};
use crate::widgets::{
    actionable_banner, card_frame, emphasized_card_frame, icon_button, numeric_input_frame,
    primary_button, secondary_button, status_pill, waveform_view,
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
    let tx = text_for(state.language);
    let mut cmds = Vec::new();

    egui::Panel::top("loopforge_topbar")
        .exact_size(52.0)
        .frame(
            egui::Frame::new()
                .fill(t.bg_panel)
                .stroke(egui::Stroke::new(1.0, t.border))
                .inner_margin(egui::Margin::symmetric(16, 8)),
        )
        .show(ui, |ui| render_top_bar(ui, &t, &tx, state, &mut cmds));

    egui::Panel::bottom("loopforge_statusbar")
        .exact_size(28.0)
        .frame(
            egui::Frame::new()
                .fill(t.bg_panel)
                .stroke(egui::Stroke::new(1.0, t.border))
                .inner_margin(egui::Margin::symmetric(16, 4)),
        )
        .show(ui, |ui| render_status_bar(ui, &t, &tx, state));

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

                render_source_controls(ui, &t, &tx, state, &mut cmds);
                ui.add_space(t.space_md);

                ui.columns(2, |cols| {
                    render_waveform_card(&mut cols[0], &t, &tx, state, &mut cmds);
                    render_key_card(&mut cols[1], &t, &tx, state, &mut cmds);
                });

                ui.add_space(t.space_md);

                ui.columns(2, |cols| {
                    render_stems_card(&mut cols[0], &t, &tx, state, &mut cmds);
                    render_midi_card(&mut cols[1], &t, &tx, state, &mut cmds);
                });
            });
        });

    if state.show_model_manager {
        render_model_manager_modal(&ctx, &t, &tx, state, &mut cmds);
    }

    cmds
}

fn render_top_bar(
    ui: &mut Ui,
    t: &DesignTokens,
    tx: &UiText,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    ui.horizontal_centered(|ui| {
        ui.add(brand_mark_image(state.theme, 20.0));
        ui.label(
            RichText::new("LOOPFORGE")
                .size(15.0)
                .color(t.text_strong)
                .strong(),
        );
        ui.add_space(t.space_xs);
        status_pill(ui, t, tx.app_subtitle, t.text_muted, t.bg_elevated);

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let theme_icon = match state.theme {
                ThemeMode::Dark => Icon::Sun,
                ThemeMode::Light => Icon::Moon,
            };
            if icon_button(ui, t, theme_icon, 16.0, true)
                .on_hover_text(tx.toggle_theme_tip)
                .clicked()
            {
                cmds.push(UiCommand::ToggleTheme);
            }

            if secondary_button(ui, t, state.language.toggle_label(), true)
                .on_hover_text(tx.toggle_lang_tip)
                .clicked()
            {
                cmds.push(UiCommand::ToggleLanguage);
            }

            if secondary_button(ui, t, tx.models_btn, true).clicked() {
                state.show_model_manager = !state.show_model_manager;
            }
        });
    });
}

fn format_mm_ss_tenths(secs: f32) -> String {
    let clamped = secs.max(0.0);
    let mins = (clamped / 60.0).floor() as u32;
    let rem = clamped - mins as f32 * 60.0;
    format!("{mins:02}:{rem:04.1}")
}

fn format_process_label(p: &AudioProcessInfo, tx: &UiText) -> String {
    if p.is_active_audio {
        format!("🔊 {} (PID {} · {})", p.name, p.pid, tx.audio_active_tag)
    } else if p.has_audio_session {
        format!("♪ {} (PID {} · {})", p.name, p.pid, tx.audio_session_tag)
    } else if p.child_count > 0 {
        format!(
            "{} (PID {} · {} {})",
            p.name,
            p.pid,
            p.child_count + 1,
            tx.procs_count_suffix
        )
    } else {
        format!("{} (PID {})", p.name, p.pid)
    }
}

fn render_source_controls(
    ui: &mut Ui,
    t: &DesignTokens,
    tx: &UiText,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    card_frame(t).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tx.source_label).color(t.text_muted).strong());
            let prev_mode = state.source_mode;
            egui::ComboBox::from_id_salt("source_mode_combo")
                .selected_text(match state.source_mode {
                    SourceMode::OfflineFile => tx.src_offline_file,
                    SourceMode::SystemDefaultLoopback => tx.src_default_loopback,
                    SourceMode::ProcessLoopback => tx.src_process_loopback,
                    SourceMode::SimulatedTestTone => tx.src_simulated,
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut state.source_mode,
                        SourceMode::OfflineFile,
                        tx.src_offline_file,
                    );
                    ui.selectable_value(
                        &mut state.source_mode,
                        SourceMode::SystemDefaultLoopback,
                        tx.src_default_loopback,
                    );
                    ui.selectable_value(
                        &mut state.source_mode,
                        SourceMode::ProcessLoopback,
                        tx.src_process_loopback,
                    );
                    ui.selectable_value(
                        &mut state.source_mode,
                        SourceMode::SimulatedTestTone,
                        tx.src_simulated,
                    );
                });

            if state.source_mode == SourceMode::ProcessLoopback
                && prev_mode != SourceMode::ProcessLoopback
                && state.processes.is_empty()
            {
                cmds.push(UiCommand::RefreshProcesses);
            }

            if state.source_mode == SourceMode::ProcessLoopback {
                ui.add(
                    egui::TextEdit::singleline(&mut state.process_search)
                        .desired_width(130.0)
                        .hint_text(tx.search_process_hint),
                );
                let filtered = filter_processes(
                    &state.processes,
                    &state.process_search,
                    state.show_system_processes,
                );
                let selected_text = state
                    .selected_pid
                    .and_then(|pid| state.processes.iter().find(|p| p.pid == pid))
                    .map(|p| format_process_label(p, tx))
                    .unwrap_or_else(|| tx.select_process.to_string());
                egui::ComboBox::from_id_salt("proc_combo")
                    .selected_text(selected_text)
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        if filtered.is_empty() {
                            ui.label(
                                RichText::new(tx.no_matching_proc)
                                    .size(11.5)
                                    .color(t.text_muted),
                            );
                        } else {
                            for proc_info in &filtered {
                                ui.selectable_value(
                                    &mut state.selected_pid,
                                    Some(proc_info.pid),
                                    format_process_label(proc_info, tx),
                                );
                            }
                        }
                    });
                if icon_button(ui, t, Icon::RefreshCw, 14.0, !state.is_capturing)
                    .on_hover_text(tx.refresh_process_tip)
                    .clicked()
                {
                    cmds.push(UiCommand::RefreshProcesses);
                }
                ui.checkbox(&mut state.show_system_processes, tx.show_system_procs);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let busy = state.busy_label.is_some();
                match state.source_mode {
                    SourceMode::OfflineFile => {
                        if primary_button(ui, t, tx.import_audio_btn, !busy && !state.is_capturing)
                            .clicked()
                        {
                            cmds.push(UiCommand::OpenAudioFile);
                        }
                    }
                    _ => {
                        if state.is_capturing {
                            let stop_btn = egui::Button::new(
                                RichText::new(tx.stop_capture_btn)
                                    .color(egui::Color32::WHITE)
                                    .strong(),
                            )
                            .fill(t.danger)
                            .corner_radius(CornerRadius::same(t.radius_sm));
                            if ui.add(stop_btn).clicked() {
                                cmds.push(UiCommand::StopCapture);
                            }
                            let timer_label =
                                format!("● {}", format_mm_ss_tenths(state.capture_wall_secs));
                            status_pill(
                                ui,
                                t,
                                &timer_label,
                                t.danger,
                                t.danger.gamma_multiply(0.14),
                            );
                        } else if primary_button(ui, t, tx.start_capture_btn, !busy).clicked() {
                            cmds.push(UiCommand::StartCapture);
                        }
                    }
                }
            });
        });
    });
}

fn format_peak_readout(peak: f32, tx: &UiText) -> String {
    if peak < 1e-4 {
        format!("{} ({})", tx.peak_label, tx.silence_label)
    } else {
        let db = 20.0 * peak.log10();
        format!("{} {db:.1} dB", tx.peak_label)
    }
}

fn render_waveform_card(
    ui: &mut Ui,
    t: &DesignTokens,
    tx: &UiText,
    state: &LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    card_frame(t).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tx.waveform_title)
                    .size(16.0)
                    .color(t.text_strong)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can_export = state.audio_label.is_some() && !state.is_capturing;
                if secondary_button(ui, t, tx.export_wav_btn, can_export).clicked() {
                    cmds.push(UiCommand::ExportRawWav);
                }
            });
        });
        ui.add_space(t.space_xs);

        // Intentionally use international SI / audio-engineering unit abbreviations (`s`, `Hz`, `ch`).
        let meta = if state.is_capturing {
            let sr = if state.capture_sample_rate > 0 {
                state.capture_sample_rate
            } else {
                48_000
            };
            format!(
                "{}  •  {}  •  {sr} Hz  •  2 ch",
                tx.capturing_hint,
                format_mm_ss_tenths(state.capture_wall_secs)
            )
        } else {
            match (&state.audio_label, state.sample_rate, state.channels) {
                (Some(label), Some(sr), Some(ch)) => {
                    format!(
                        "{label}  •  {:.2} s  •  {sr} Hz  •  {ch} ch  •  {}",
                        state.duration_secs,
                        format_peak_readout(state.audio_peak, tx)
                    )
                }
                _ => tx.no_audio_meta.to_string(),
            }
        };
        ui.label(RichText::new(meta).size(11.5).color(t.text_muted));
        ui.add_space(t.space_sm);

        let (peaks, hint) = if state.is_capturing {
            (state.capture_peaks_live.as_slice(), tx.capturing_hint)
        } else {
            (state.waveform_peaks.as_slice(), tx.waveform_empty_hint)
        };
        waveform_view(ui, t, peaks, state.live_peak, hint);

        if state.is_capturing && state.capture_wall_secs > 3.0 && state.capture_max_peak < 0.001 {
            ui.add_space(t.space_xs);
            ui.label(
                RichText::new(tx.capture_silent_hint)
                    .size(11.5)
                    .color(t.warn),
            );
        }
    });
}

fn render_key_card(
    ui: &mut Ui,
    t: &DesignTokens,
    tx: &UiText,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    card_frame(t).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tx.key_title)
                    .size(16.0)
                    .color(t.text_strong)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can_run = state.audio_label.is_some()
                    && !state.is_capturing
                    && state.busy_label.is_none();
                if secondary_button(ui, t, tx.detect_key_btn, can_run).clicked() {
                    cmds.push(UiCommand::RunKeyDetection);
                }
            });
        });
        ui.add_space(t.space_xs);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tx.model_label).size(12.0).color(t.text_muted));
            let selected_text = match state.key_detector_kind {
                KeyDetectorKind::DroneV2 => tx.key_model_drone,
                KeyDetectorKind::SheetSage2Refined => tx.key_model_sheetsage,
            };
            egui::ComboBox::from_id_salt("key_model_combo")
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut state.key_detector_kind,
                        KeyDetectorKind::DroneV2,
                        tx.key_model_drone,
                    );
                    ui.selectable_value(
                        &mut state.key_detector_kind,
                        KeyDetectorKind::SheetSage2Refined,
                        tx.key_model_sheetsage,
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
                        RichText::new(format!(
                            "{}: {}",
                            tx.relative_label,
                            res.primary.relative().display_name()
                        ))
                        .size(12.0)
                        .color(t.text_muted),
                    );
                });
            });
            ui.add_space(t.space_xs);
            ui.add(
                ProgressBar::new(res.confidence.clamp(0.0, 1.0)).text(format!(
                    "{} {:.1}%  •  {:.0} ms",
                    tx.confidence_prefix,
                    res.confidence * 100.0,
                    res.elapsed_ms
                )),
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
            ui.label(RichText::new("—").size(28.0).color(t.text_muted).strong());
            ui.label(
                RichText::new(tx.key_empty_hint)
                    .size(12.0)
                    .color(t.text_muted),
            );
        }
    });
}

fn render_stems_card(
    ui: &mut Ui,
    t: &DesignTokens,
    tx: &UiText,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    let required_model_id = match state.separation_model {
        SeparationModelKind::MdxNet2Stem => ModelId::MdxNet2Stem,
        SeparationModelKind::HtDemucs6s => ModelId::HtDemucs6s,
    };
    let model_ready = state
        .model_rows
        .iter()
        .find(|r| r.id == required_model_id)
        .is_some_and(|r| matches!(r.status, ModelStatus::Ready { .. }));

    emphasized_card_frame(t).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tx.stems_title)
                    .size(16.0)
                    .color(t.text_strong)
                    .strong(),
            );
            if state.has_stems {
                status_pill(ui, t, tx.stems_ready_badge, t.ok, t.ok.gamma_multiply(0.14));
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new(tx.model_label).size(12.0).color(t.text_muted));
            let mut next_model = state.separation_model;
            let selected_text = match state.separation_model {
                SeparationModelKind::MdxNet2Stem => tx.sep_model_2stem,
                SeparationModelKind::HtDemucs6s => tx.sep_model_6stem,
            };
            egui::ComboBox::from_id_salt("sep_model_combo")
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut next_model,
                        SeparationModelKind::MdxNet2Stem,
                        tx.sep_model_2stem,
                    );
                    ui.selectable_value(
                        &mut next_model,
                        SeparationModelKind::HtDemucs6s,
                        tx.sep_model_6stem,
                    );
                });
            if next_model != state.separation_model {
                cmds.push(UiCommand::SelectSeparationModel(next_model));
            }
        });
        let desc = match state.separation_model {
            SeparationModelKind::MdxNet2Stem => tx.stems_desc_2,
            SeparationModelKind::HtDemucs6s => tx.stems_desc_6,
        };
        ui.label(RichText::new(desc).size(11.5).color(t.text_muted));

        if !model_ready {
            ui.add_space(t.space_xs);
            ui.horizontal_wrapped(|ui| {
                status_pill(
                    ui,
                    t,
                    tx.model_not_ready_tag,
                    t.warn,
                    t.warn.gamma_multiply(0.14),
                );
                if secondary_button(ui, t, tx.open_models_link, true).clicked() {
                    cmds.push(UiCommand::OpenModelManager);
                }
            });
        }

        if let Some((done, total)) = state.separation_progress {
            let (frac, label) = if total > 0 {
                (
                    (done as f32 / total as f32).clamp(0.0, 1.0),
                    format!("{} {done}/{total}", tx.sep_progress_prefix),
                )
            } else {
                (0.0, format!("{} ...", tx.sep_progress_prefix))
            };
            ui.add_space(t.space_xs);
            ui.add(ProgressBar::new(frac).text(label));
        }
        ui.add_space(t.space_sm);
        ui.horizontal_wrapped(|ui| {
            for &kind in &state.last_stem_kinds {
                let mut checked = state.export_selected.contains(&kind);
                let label = match state.language {
                    Language::ZhCn => kind.display_name_zh(),
                    Language::En => kind.display_name_en(),
                };
                if ui.checkbox(&mut checked, label).changed() {
                    if checked {
                        state.export_selected.insert(kind);
                    } else {
                        state.export_selected.remove(&kind);
                    }
                }
            }
        });
        ui.add_space(t.space_sm);
        ui.horizontal_wrapped(|ui| {
            let can_run =
                state.audio_label.is_some() && !state.is_capturing && state.busy_label.is_none();
            if secondary_button(ui, t, tx.separate_stems_btn, can_run).clicked() {
                cmds.push(UiCommand::RunStemSeparation);
            }
            if secondary_button(
                ui,
                t,
                tx.export_selected_wav_btn,
                state.has_stems && !state.export_selected.is_empty(),
            )
            .clicked()
            {
                cmds.push(UiCommand::ExportSelectedStems);
            }
            if secondary_button(
                ui,
                t,
                tx.export_mixed_wav_btn,
                state.has_stems && state.export_selected.len() >= 2,
            )
            .clicked()
            {
                cmds.push(UiCommand::ExportMixedStems);
            }
        });
    });
}

fn render_midi_card(
    ui: &mut Ui,
    t: &DesignTokens,
    tx: &UiText,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    card_frame(t).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tx.midi_title)
                    .size(16.0)
                    .color(t.text_strong)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                numeric_input_frame(t).show(ui, |ui| {
                    ui.add(
                        egui::DragValue::new(&mut state.bpm)
                            .range(40.0..=240.0)
                            .speed(0.5)
                            .suffix(" BPM"),
                    )
                    .on_hover_text(tx.tempo_tip);
                });
                ui.label(RichText::new(tx.tempo_label).size(12.0).color(t.text_muted));
            });
        });
        ui.label(RichText::new(tx.midi_desc).size(11.5).color(t.text_muted));
        ui.add_space(t.space_sm);
        let can_run =
            state.audio_label.is_some() && !state.is_capturing && state.busy_label.is_none();
        ui.horizontal(|ui| {
            if secondary_button(ui, t, tx.transcribe_drums_btn, can_run).clicked() {
                cmds.push(UiCommand::RunDrumTranscription);
            }
            if secondary_button(ui, t, tx.export_drums_btn, state.drum_hit_count.is_some())
                .clicked()
            {
                cmds.push(UiCommand::ExportDrumsMidi);
            }
            if let Some(count) = state.drum_hit_count {
                ui.label(
                    RichText::new(format!("{count} {}", tx.hits_unit))
                        .size(12.0)
                        .color(t.text_muted),
                );
            }
        });
        ui.horizontal(|ui| {
            if secondary_button(ui, t, tx.transcribe_bass_btn, can_run).clicked() {
                cmds.push(UiCommand::RunBassTranscription);
            }
            if secondary_button(ui, t, tx.export_bass_btn, state.bass_note_count.is_some())
                .clicked()
            {
                cmds.push(UiCommand::ExportBassMidi);
            }
            if let Some(count) = state.bass_note_count {
                ui.label(
                    RichText::new(format!("{count} {}", tx.notes_unit))
                        .size(12.0)
                        .color(t.text_muted),
                );
            }
        });
    });
}

fn format_bytes_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

fn render_model_manager_modal(
    ctx: &Context,
    t: &DesignTokens,
    tx: &UiText,
    state: &mut LoopforgeUiState,
    cmds: &mut Vec<UiCommand>,
) {
    let mut open = state.show_model_manager;
    let mut copied_notice = false;
    Window::new(tx.modal_title)
        .open(&mut open)
        .collapsible(false)
        .movable(true)
        .resizable(true)
        .default_size([720.0, 480.0])
        .min_size([520.0, 300.0])
        .max_height(560.0)
        .show(ctx, |ui| {
            if let Some(banner) = state.model_modal_banner.clone()
                && actionable_banner(ui, t, &banner)
            {
                cmds.push(UiCommand::DismissModelBanner);
            }
            if state.model_modal_banner.is_some() {
                ui.add_space(t.space_xs);
            }

            let mut offline = state.offline_mode;
            if ui.checkbox(&mut offline, tx.offline_modal_label).changed() {
                cmds.push(UiCommand::ToggleOfflineMode);
            }

            ui.label(
                RichText::new(format!(
                    "{}{}",
                    tx.modal_dir_prefix,
                    state.models_dir.display()
                ))
                .monospace()
                .size(11.5)
                .color(t.text_muted),
            );
            ui.label(
                RichText::new(tx.modal_hash_note)
                    .size(11.5)
                    .color(t.text_muted),
            );
            ui.add_space(t.space_sm);

            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for row in &state.model_rows {
                        card_frame(t).show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(&row.display_name)
                                        .color(t.text_strong)
                                        .strong(),
                                );
                                let (lic_fg, lic_bg, lic_tag) = if row.commercial_use_allowed {
                                    (
                                        t.ok,
                                        t.ok.gamma_multiply(0.14),
                                        format!("{} · {}", row.license_name, tx.lic_commercial_ok),
                                    )
                                } else {
                                    (
                                        t.warn,
                                        t.warn.gamma_multiply(0.14),
                                        format!("{} · {}", row.license_name, tx.lic_non_commercial),
                                    )
                                };
                                status_pill(ui, t, &lic_tag, lic_fg, lic_bg);
                            });
                            ui.label(RichText::new(&row.role).size(11.5).color(t.text_muted));
                            let hash_text = row
                                .expected_sha256_prefix
                                .as_deref()
                                .map(|h| format!("SHA-256: {h}…"))
                                .unwrap_or_else(|| tx.hash_pending.to_string());
                            let status_meta = match &row.status {
                                ModelStatus::Ready { .. } => (tx.status_ready, t.ok),
                                ModelStatus::PartialDownload { .. } => (tx.status_partial, t.warn),
                                ModelStatus::Corrupted { .. } => (tx.status_corrupted, t.danger),
                                ModelStatus::NotInstalled => {
                                    (tx.status_not_installed, t.text_muted)
                                }
                                ModelStatus::UnconfiguredSlot => (tx.status_optional, t.text_muted),
                            };
                            ui.horizontal_wrapped(|ui| {
                                status_pill(
                                    ui,
                                    t,
                                    status_meta.0,
                                    status_meta.1,
                                    status_meta.1.gamma_multiply(0.14),
                                );
                                ui.label(
                                    RichText::new(hash_text)
                                        .monospace()
                                        .size(11.0)
                                        .color(t.text_muted),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let can_import =
                                        row.expected_sha256_prefix.is_some() && !row.is_downloading;
                                    if secondary_button(ui, t, tx.import_local_btn, can_import)
                                        .clicked()
                                    {
                                        cmds.push(UiCommand::ImportModelFile(row.id));
                                    }
                                    if let Some(url) = &row.download_url
                                        && secondary_button(ui, t, tx.copy_url_btn, true).clicked()
                                    {
                                        ctx.copy_text(url.clone());
                                        copied_notice = true;
                                    }
                                    if row.is_downloading {
                                        secondary_button(ui, t, tx.downloading_btn, false);
                                        ui.spinner();
                                    } else {
                                        let can_download = !state.offline_mode
                                            && row.has_download_url
                                            && row.expected_sha256_prefix.is_some();
                                        if secondary_button(ui, t, tx.download_btn, can_download)
                                            .on_disabled_hover_text(if state.offline_mode {
                                                tx.download_disabled_offline
                                            } else {
                                                tx.download_disabled_unconfigured
                                            })
                                            .clicked()
                                        {
                                            cmds.push(UiCommand::DownloadModel(row.id));
                                        }
                                    }
                                });
                            });
                            if row.is_downloading || row.active_progress.is_some() {
                                let (frac, text) = match row.active_progress {
                                    Some(prog) => {
                                        let frac = prog
                                            .total_bytes
                                            .filter(|&tot| tot > 0)
                                            .map(|tot| {
                                                (prog.downloaded_bytes as f32 / tot as f32)
                                                    .clamp(0.0, 1.0)
                                            })
                                            .unwrap_or(0.0);
                                        let text = if prog.downloaded_bytes == 0 {
                                            tx.connecting_label.to_string()
                                        } else if let Some(tot) = prog.total_bytes {
                                            format!(
                                                "{} / {}",
                                                format_bytes_mb(prog.downloaded_bytes),
                                                format_bytes_mb(tot)
                                            )
                                        } else {
                                            format_bytes_mb(prog.downloaded_bytes)
                                        };
                                        (frac, text)
                                    }
                                    None => (0.0, tx.connecting_label.to_string()),
                                };
                                ui.add_space(t.space_xs);
                                ui.add(ProgressBar::new(frac).text(text));
                            }
                        });
                        ui.add_space(t.space_xs);
                    }
                });
        });
    if copied_notice {
        state.model_modal_banner = Some(ActionBanner {
            kind: BannerKind::Info,
            title: tx.url_copied_title.to_string(),
            detail: tx.url_copied_detail.to_string(),
        });
    }
    state.show_model_manager = open;
}

fn render_status_bar(ui: &mut Ui, t: &DesignTokens, tx: &UiText, state: &LoopforgeUiState) {
    ui.horizontal_centered(|ui| {
        let dot_color = if state.runtime_available {
            t.ok
        } else {
            t.warn
        };
        let label = if state.runtime_available {
            state.runtime_summary.as_str()
        } else {
            tx.runtime_missing_label
        };
        status_pill(ui, t, label, dot_color, dot_color.gamma_multiply(0.14));
        if state.offline_mode {
            status_pill(ui, t, tx.offline_badge, t.warn, t.warn.gamma_multiply(0.14));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                    .size(10.5)
                    .color(t.text_muted),
            );
            ui.add(brand_mark_image(state.theme, 14.0));
            ui.add_space(t.space_sm);
            if let Some(busy) = &state.busy_label {
                ui.label(RichText::new(busy).size(11.0).color(t.accent));
                ui.spinner();
            } else {
                ui.label(
                    RichText::new(tx.idle_local_only)
                        .size(11.0)
                        .color(t.text_muted),
                );
            }
        });
    });
}
