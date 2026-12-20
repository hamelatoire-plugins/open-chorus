use crate::accessibility::{key_step, param_step};
use crate::chorus::{voice_delay_ms, MAX_VOICES};
use crate::lfo::shape_value;
use crate::presets::{current, KEPT, PRESETS};
use crate::user_presets::{Factory, PresetMenu};
use crate::update_check::{self, Notice, Updates};
use crate::{CharacterParam, ChorusParams, ModeParam, OpenChorus, Shared, FLOOR_DB};
use egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape as Path, Stroke, Vec2};
use nice_plug::{context::gui::GuiContext, editor::dpi::LogicalSize, prelude::*};
use nice_plug_egui::{
    create_egui_editor, resizable_window::ResizableWindow, EguiEditor, EguiEditorState,
    EguiNiceSettings, NiceEguiApp, RepaintNotifier,
};
use std::collections::VecDeque;
use std::f32::consts::PI;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

const BACKGROUND: Color32 = Color32::from_rgb(18, 22, 28);
const PANEL: Color32 = Color32::from_rgb(27, 34, 43);
const GRAPH: Color32 = Color32::from_rgb(13, 17, 23);
const GRID: Color32 = Color32::from_rgb(44, 53, 66);
const FAINT: Color32 = Color32::from_rgb(28, 35, 45);
const LABEL: Color32 = Color32::from_rgb(130, 142, 158);
const TEXT: Color32 = Color32::from_gray(220);
const ACCENT: Color32 = Color32::from_rgb(110, 200, 220);
const NEGATIVE: Color32 = Color32::from_rgb(240, 160, 70);
const LEVEL: Color32 = Color32::from_rgb(90, 200, 130);
const HOT: Color32 = Color32::from_rgb(235, 80, 70);
/// Secondary text: the smallest grey with 4.5:1 contrast on every panel (ADR 0019).
const DIM: Color32 = Color32::from_gray(136);
/// A control that does nothing in this layout (Spread and Width on a mono track). Inactive
/// controls are exempt from the contrast minimum, and they should read as off.
const DISABLED: Color32 = Color32::from_gray(80);
/// One colour per voice.
const VOICE: [Color32; MAX_VOICES] = [
    Color32::from_rgb(110, 200, 220),
    Color32::from_rgb(190, 130, 240),
    Color32::from_rgb(240, 170, 90),
    Color32::from_rgb(120, 220, 140),
];

const WINDOW_SIZE: LogicalSize<f32> = LogicalSize::new(1000.0, 620.0);
const MIN_SIZE: LogicalSize<f32> = LogicalSize::new(960.0, 580.0);

/// The bottom row's grid, in knob cells: Modulation 6, Delay 4 and Output 3 in the advanced view.
const CELLS: f32 = 13.0;

const METER_MIN: f32 = -60.0;
const METER_MAX: f32 = 6.0;
const FALL_DB_PER_SECOND: f32 = 30.0;
/// How many frames of voice motion the trace keeps.
const HISTORY: usize = 300;

pub type Editor = EguiEditor<ChorusEditor>;

pub fn default_state() -> Arc<EguiEditorState> {
    EguiEditorState::from_size(WINDOW_SIZE, 1.0)
}

pub fn create(editor_state: Arc<EguiEditorState>, params: Arc<ChorusParams>, shared: Arc<Shared>) -> Option<Editor> {
    create_egui_editor(
        editor_state,
        RepaintNotifier::new(),
        EguiNiceSettings::new().with_resize_hint(ResizeHint::resizable().with_min_logical_size(MIN_SIZE)),
        ChorusEditor {
            presets: PresetMenu::new(OpenChorus::NAME, OpenChorus::CLAP_ID, &KEPT, params.user_preset.clone()),
            params,
            shared,
            gui: None,
            meters: Meters::default(),
            history: VecDeque::with_capacity(HISTORY),
            updates: Updates::new(),
        },
    )
}

/// The meters as drawn: they jump up to a new peak and fall back slowly.
struct Meters {
    input: [f32; 2],
    output: [f32; 2],
    last: Option<Instant>,
}

impl Default for Meters {
    fn default() -> Self {
        Self { input: [FLOOR_DB; 2], output: [FLOOR_DB; 2], last: None }
    }
}

impl Meters {
    fn update(&mut self, shared: &Shared) {
        let now = Instant::now();
        let fall = self.last.map_or(0.0, |t| (now - t).as_secs_f32()) * FALL_DB_PER_SECOND;
        self.last = Some(now);
        for c in 0..2 {
            self.input[c] = (self.input[c] - fall).max(shared.input_peak[c].swap(FLOOR_DB, Ordering::Relaxed));
            self.output[c] = (self.output[c] - fall).max(shared.output_peak[c].swap(FLOOR_DB, Ordering::Relaxed));
        }
    }
}

/// Where the voices were at one editor frame.
#[derive(Clone, Copy)]
struct Snapshot {
    delay: [[f32; 2]; MAX_VOICES],
    gain: [f32; MAX_VOICES],
}

impl Snapshot {
    fn read(shared: &Shared) -> Self {
        Self {
            delay: std::array::from_fn(|v| std::array::from_fn(|c| shared.voice_delay[v][c].load(Ordering::Relaxed))),
            gain: std::array::from_fn(|v| shared.voice_gain[v].load(Ordering::Relaxed)),
        }
    }
}

pub struct ChorusEditor {
    params: Arc<ChorusParams>,
    shared: Arc<Shared>,
    /// Only set while the window is open.
    gui: Option<GuiContext>,
    meters: Meters,
    /// The newest snapshot is at the back.
    history: VecDeque<Snapshot>,
    /// The preset menu, with the user presets (ADR 0014).
    presets: PresetMenu,
    /// The opt-in update notice (ADR 0016).
    updates: Updates,
}

impl NiceEguiApp for ChorusEditor {
    fn build(
        &mut self,
        ctx: egui::Context,
        gui: GuiContext,
        _frame: &mut nice_plug_egui::Frame,
    ) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        let mut style = (*ctx.global_style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = BACKGROUND;
        style.visuals.selection.bg_fill = ACCENT.gamma_multiply(0.6);
        ctx.set_global_style(style);
        self.gui = Some(gui);
        self.presets.refresh();
        // Only does anything if the user has turned the update check on (ADR 0016).
        self.updates.start();
        Ok(())
    }

    fn editor_closed(&mut self) {
        self.gui = None;
        self.history.clear();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut nice_plug_egui::Frame) {
        let Some(gui) = self.gui.as_ref() else {
            return;
        };
        let setter = &gui.param_setter();
        let (params, shared) = (&*self.params, &*self.shared);
        self.meters.update(shared);
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(Snapshot::read(shared));
        let (meters, history) = (&self.meters, &self.history);
        ui.ctx().request_repaint();

        ResizableWindow::new("resize")
            .min_size(Vec2::new(MIN_SIZE.width, MIN_SIZE.height))
            .show(ui, |ui| {
                egui::Frame::default().inner_margin(10.0).show(ui, |ui| {
                    top_bar(ui, gui, setter, params, &mut self.presets, &mut self.updates);
                    ui.add_space(6.0);

                    let full = ui.available_rect_before_wrap();
                    ui.allocate_rect(full, Sense::hover());
                    let gap = 10.0;
                    let bottom = Rect::from_min_max(Pos2::new(full.left(), full.bottom() - 150.0), full.max);
                    let top = Rect::from_min_max(full.min, Pos2::new(full.right(), bottom.top() - gap));
                    let meters_rect = Rect::from_min_max(Pos2::new(top.right() - 120.0, top.top()), top.max);
                    let lfo_rect = Rect::from_min_max(
                        Pos2::new(meters_rect.left() - gap - 250.0, top.top()),
                        Pos2::new(meters_rect.left() - gap, top.bottom()),
                    );
                    let motion_rect = Rect::from_min_max(top.min, Pos2::new(lfo_rect.left() - gap, top.bottom()));

                    motion_view(ui, motion_rect, params, shared, history);
                    lfo_view(ui, lfo_rect, params, shared, history.back());
                    level_meters(ui, meters_rect, meters, shared, params);
                    if params.advanced_view.load(Ordering::Relaxed) {
                        controls(ui, setter, bottom, params, shared);
                    } else {
                        simple_controls(ui, setter, bottom, params, shared);
                    }
                });
            });
    }
}

fn set<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

fn top_bar(
    ui: &mut egui::Ui,
    gui: &GuiContext,
    setter: &ParamSetter,
    params: &ChorusParams,
    presets: &mut PresetMenu,
    updates: &mut Updates,
) {
    ui.horizontal(|ui| {
        // The title is the update menu (ADR 0016), so the header keeps its width.
        update_menu(ui, updates);
        ui.add_space(4.0);
        let advanced = params.advanced_view.load(Ordering::Relaxed);
        for (text, value, hover) in [
            ("SIMPLE", false, "The main controls only. The hidden ones keep working as set"),
            ("ADVANCED", true, "Every control: tempo sync, spread, delay, feedback, low cut and output"),
        ] {
            if ui.add_sized([70.0, 22.0], egui::Button::selectable(advanced == value, text)).on_hover_text(hover).clicked() {
                params.advanced_view.store(value, Ordering::Relaxed);
            }
        }
        ui.add_space(4.0);
        let mode = params.mode.value();
        for (m, text, hover) in [
            (ModeParam::Classic, "CLASSIC", "A sine LFO with every voice around the same delay"),
            (ModeParam::Ensemble, "ENSEMBLE", "Subtle and wide: a triangle LFO with a faster shimmer on top, and a darker wet sound"),
            (ModeParam::Lush, "LUSH", "Thick: each voice sits at a longer delay than the one before"),
        ] {
            if ui
                .add_sized([72.0, 22.0], egui::Button::selectable(mode == m, text).wrap_mode(egui::TextWrapMode::Extend))
                .on_hover_text(hover)
                .clicked()
                && mode != m
            {
                set(setter, &params.mode, m);
            }
        }
        ui.add_space(4.0);
        // No "PRESET" label, so the menu and its buttons fit at the minimum width.
        let factory: Vec<Factory> = PRESETS.iter().map(|p| Factory { name: p.name, description: p.description }).collect();
        let selected = current(params).and_then(|c| PRESETS.iter().position(|p| p.name == c.name));
        if let Some(preset) = presets.ui(ui, params, gui, &factory, selected).and_then(|i| PRESETS.get(i)) {
            preset.apply(params, gui);
        }
    });
}

/// The header's title, which opens the update menu (ADR 0016): the notice when a newer release
/// is out, and the opt-in setting. The text says exactly what is sent. Nothing is downloaded or
/// installed.
fn update_menu(ui: &mut egui::Ui, updates: &mut Updates) {
    let notice: Option<Notice> = updates.visible();
    // A new release lights the title, so the notice can't be missed or mistaken for the idle menu.
    let label = match &notice {
        Some(_) => RichText::new("OPEN CHORUS  NEW").size(17.0).strong().color(NEGATIVE),
        None => RichText::new("OPEN CHORUS").size(17.0).strong().color(Color32::from_gray(225)),
    };
    let hover = match &notice {
        Some(n) => format!("{} is out. Version, updates and the update check", n.tag),
        None => format!("Version {}, and the update check", update_check::CURRENT),
    };
    egui::ComboBox::from_id_salt("update-menu").selected_text(label).show_ui(ui, |ui| {
        ui.set_min_width(260.0);
        ui.label(RichText::new(format!("Open Chorus {}", update_check::CURRENT)).color(LABEL));
        if let Some(n) = &notice {
            ui.label(format!("{} is out.", n.tag));
            if ui.button("Open release page").clicked() {
                update_check::open_release_page(&n.url);
            }
            if ui.button("Skip this version").clicked() {
                updates.skip(&n.tag);
            }
            if ui.button("Dismiss").clicked() {
                updates.dismiss();
            }
        }
        ui.separator();
        let mut on = updates.state.enabled;
        if ui.checkbox(&mut on, "Check for updates").changed() {
            updates.set_enabled(on);
        }
        ui.label(
            RichText::new("Off by default. When on, at most once a day, it asks GitHub for the latest release. Sent: your IP address and this plugin's version. Nothing is downloaded or installed.")
                .small(),
        );
    })
    .response
    .on_hover_text(hover);
}

/// The two characters (ADR 0020), as two stacked buttons in `area`.
fn character_buttons(ui: &mut egui::Ui, setter: &ParamSetter, params: &ChorusParams, area: Rect) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
    child.spacing_mut().item_spacing = Vec2::new(4.0, 8.0);
    let w = area.width();
    let character = params.character.value();
    for (c, text, hover) in [
        (CharacterParam::Clean, "CLEAN", "A clean, interpolated delay line: every harmonic, and the stereo as set"),
        (
            CharacterParam::BucketBrigade,
            "BBD",
            "Bucket brigade, like an analogue chorus pedal: a darker top, a steeper low cut, and the left and right voices a little apart",
        ),
    ] {
        if child.add_sized([w, 24.0], egui::Button::selectable(character == c, text)).on_hover_text(hover).clicked() && character != c {
            set(setter, &params.character, c);
        }
    }
}

/// The range of delays the trace shows, in ms, and its grid step: from a little under the
/// knob's delay to a little over the longest delay any active voice can reach.
fn scale(params: &ChorusParams) -> (f32, f32, f32) {
    let mode = params.mode.value().mode();
    let voices = params.voices.value().max(1) as usize;
    let delay = params.delay.value();
    let most = voice_delay_ms(mode, voices - 1, voices, delay, params.depth.value(), 1.0, 1.0);
    let span = most - delay;
    let step = if span > 12.0 { 5.0 } else if span > 5.0 { 2.0 } else if span > 2.0 { 1.0 } else { 0.5 };
    let bottom = (((delay - step) / step).floor() * step).max(0.0);
    let top = ((most + step * 0.5) / step).ceil() * step;
    (bottom, top, step)
}

/// Each voice's delay over the last few seconds: left solid, right faint.
fn motion_view(ui: &mut egui::Ui, rect: Rect, params: &ChorusParams, shared: &Shared, history: &VecDeque<Snapshot>) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, GRAPH);
    let plot = Rect::from_min_max(rect.min + Vec2::new(40.0, 32.0), rect.max - Vec2::new(14.0, 24.0));
    let (bottom, top, step) = scale(params);
    let y_of = |ms: f32| plot.bottom() - ((ms - bottom) / (top - bottom)).clamp(0.0, 1.0) * plot.height();
    let mut ms = bottom;
    while ms <= top + 0.01 {
        let y = y_of(ms);
        painter.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0, FAINT));
        let text = if step < 1.0 { format!("{ms:.1}") } else { format!("{ms:.0}") };
        painter.text(Pos2::new(plot.left() - 6.0, y), Align2::RIGHT_CENTER, text, FontId::proportional(10.0), DIM);
        ms += step;
    }
    painter.text(Pos2::new(plot.left() - 6.0, plot.bottom() + 6.0), Align2::RIGHT_TOP, "ms", FontId::proportional(10.0), DIM);
    painter.text(Pos2::new(plot.right(), plot.bottom() + 6.0), Align2::RIGHT_TOP, "now", FontId::proportional(10.0), DIM);

    // The sweep of the knobs' delay and depth, shaded.
    let (delay, depth) = (params.delay.value(), params.depth.value());
    painter.rect_filled(Rect::from_x_y_ranges(plot.x_range(), y_of(delay + depth)..=y_of(delay)), 0.0, ACCENT.gamma_multiply(0.06));

    let stereo = shared.channels.load(Ordering::Relaxed) > 1;
    let n = history.len();
    if n >= 2 {
        let x_of = |i: usize| plot.right() - (n - 1 - i) as f32 / (HISTORY - 1) as f32 * plot.width();
        for v in (0..MAX_VOICES).rev() {
            for c in (0..if stereo { 2 } else { 1 }).rev() {
                // Break the line where the voice is off.
                let mut run: Vec<Pos2> = Vec::new();
                let flush = |run: &mut Vec<Pos2>, alpha: f32| {
                    if run.len() > 1 {
                        let width = if c == 0 { 2.0 } else { 1.2 };
                        painter.add(Path::line(std::mem::take(run), Stroke::new(width, VOICE[v].gamma_multiply(alpha))));
                    }
                    run.clear();
                };
                let alpha = if c == 0 { 1.0 } else { 0.45 };
                for (i, snap) in history.iter().enumerate() {
                    if snap.gain[v] > 0.0 {
                        run.push(Pos2::new(x_of(i), y_of(snap.delay[v][c])));
                    } else {
                        flush(&mut run, alpha);
                    }
                }
                flush(&mut run, alpha);
            }
        }
        if let Some(last) = history.back() {
            for (v, color) in VOICE.iter().enumerate() {
                if last.gain[v] > 0.0 {
                    painter.circle_filled(Pos2::new(plot.right(), y_of(last.delay[v][0])), 4.5, *color);
                }
            }
        }
    }

    painter.text(rect.left_top() + Vec2::new(12.0, 8.0), Align2::LEFT_TOP, "VOICES", FontId::proportional(12.0), LABEL);
    painter.text(
        rect.left_top() + Vec2::new(70.0, 8.0),
        Align2::LEFT_TOP,
        if stereo { "delay of each voice over time  (left solid, right faint)" } else { "delay of each voice over time" },
        FontId::proportional(12.0),
        DIM,
    );
    painter.text(
        rect.right_top() + Vec2::new(-12.0, 8.0),
        Align2::RIGHT_TOP,
        format!(
            "{}  {}  {} voice{}",
            params.mode,
            params.character,
            params.voices.value(),
            if params.voices.value() == 1 { "" } else { "s" }
        ),
        FontId::proportional(12.0),
        TEXT,
    );
}

/// One cycle of the LFO with a dot where each voice is in it.
fn lfo_view(ui: &mut egui::Ui, rect: Rect, params: &ChorusParams, shared: &Shared, last: Option<&Snapshot>) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, GRAPH);
    let plot = Rect::from_min_max(rect.min + Vec2::new(12.0, 34.0), rect.max - Vec2::new(12.0, 40.0));
    let shape = params.mode.value().mode().shape();
    let y_of = |v: f32| plot.center().y - v * plot.height() * 0.5;
    painter.line_segment([Pos2::new(plot.left(), plot.center().y), Pos2::new(plot.right(), plot.center().y)], Stroke::new(1.0, GRID));
    for v in [-1.0, 1.0] {
        painter.line_segment([Pos2::new(plot.left(), y_of(v)), Pos2::new(plot.right(), y_of(v))], Stroke::new(1.0, FAINT));
    }
    let points: Vec<Pos2> = (0..=300)
        .map(|i| {
            let p = i as f32 / 300.0;
            Pos2::new(plot.left() + p * plot.width(), y_of(shape_value(shape, p as f64)))
        })
        .collect();
    painter.add(Path::line(points, Stroke::new(2.0, LABEL.gamma_multiply(0.6))));

    let stereo = shared.channels.load(Ordering::Relaxed) > 1;
    let spread = params.spread.value() / 360.0;
    for v in (0..MAX_VOICES).rev() {
        if last.is_none_or(|s| s.gain[v] <= 0.0) {
            continue;
        }
        let phase = shared.voice_phase[v].load(Ordering::Relaxed);
        if stereo && spread > 0.0 {
            let p = (phase + spread).rem_euclid(1.0);
            let pos = Pos2::new(plot.left() + p * plot.width(), y_of(shape_value(shape, p as f64)));
            painter.circle_stroke(pos, 4.5, Stroke::new(1.5, VOICE[v]));
        }
        let pos = Pos2::new(plot.left() + phase * plot.width(), y_of(shape_value(shape, phase as f64)));
        painter.circle_filled(pos, 5.0, VOICE[v]);
    }

    painter.text(rect.left_top() + Vec2::new(12.0, 8.0), Align2::LEFT_TOP, "LFO", FontId::proportional(12.0), LABEL);
    // The host's tempo, lit while the transport plays (moved here from the header to make room
    // for the update menu, ADR 0016).
    let tempo = shared.tempo.load(Ordering::Relaxed);
    let playing = shared.playing.load(Ordering::Relaxed);
    let text = if tempo > 0.0 { format!("{tempo:.1} BPM") } else { "no host tempo".to_owned() };
    painter.text(rect.left_top() + Vec2::new(46.0, 8.0), Align2::LEFT_TOP, text, FontId::proportional(12.0), if playing { ACCENT } else { DIM });
    let rate = if params.sync.value() { params.division.to_string() } else { params.rate.to_string() };
    painter.text(rect.right_top() + Vec2::new(-12.0, 8.0), Align2::RIGHT_TOP, rate, FontId::proportional(12.0), TEXT);
    let legend = if stereo { "dots: left   rings: right" } else { "one dot per voice" };
    painter.text(Pos2::new(rect.center().x, rect.bottom() - 12.0), Align2::CENTER_BOTTOM, legend, FontId::proportional(11.0), DIM);
}

fn level_meters(ui: &mut egui::Ui, rect: Rect, meters: &Meters, shared: &Shared, params: &ChorusParams) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, PANEL);
    let channels = shared.channels.load(Ordering::Relaxed).clamp(1, 2);
    // The mix as a dry/wet bar along the bottom.
    let mix_bar = Rect::from_min_max(Pos2::new(rect.left() + 10.0, rect.bottom() - 18.0), Pos2::new(rect.right() - 10.0, rect.bottom() - 12.0));
    let bars = Rect::from_min_max(rect.min + Vec2::new(8.0, 30.0), Pos2::new(rect.right() - 8.0, mix_bar.top() - 44.0));
    let column = bars.width() / 2.0;
    let y_of = |db: f32| bars.bottom() - ((db - METER_MIN) / (METER_MAX - METER_MIN)).clamp(0.0, 1.0) * bars.height();
    for (index, (title, values)) in [("IN", &meters.input), ("OUT", &meters.output)].into_iter().enumerate() {
        let area = Rect::from_min_size(Pos2::new(bars.left() + column * index as f32, bars.top()), Vec2::new(column, bars.height()));
        let width = (column - 14.0) / channels as f32;
        for (c, &db) in values[..channels].iter().enumerate() {
            let left = area.left() + 5.0 + c as f32 * (width + 3.0);
            let bar = Rect::from_min_max(Pos2::new(left, area.top()), Pos2::new(left + width, area.bottom()));
            painter.rect_filled(bar, 2.0, GRAPH);
            let color = if db > 0.0 { HOT } else if db > -6.0 { Color32::from_rgb(230, 200, 80) } else { LEVEL };
            painter.rect_filled(Rect::from_min_max(Pos2::new(bar.left(), y_of(db)), bar.max), 2.0, color);
        }
        let y0 = y_of(0.0);
        painter.line_segment([Pos2::new(area.left() + 3.0, y0), Pos2::new(area.right() - 3.0, y0)], Stroke::new(1.0, LABEL));
        painter.text(Pos2::new(area.center().x, rect.top() + 10.0), Align2::CENTER_TOP, title, FontId::proportional(12.0), LABEL);
        let peak = values[..channels].iter().copied().fold(FLOOR_DB, f32::max);
        let text = if peak <= METER_MIN { "-∞".to_owned() } else { format!("{peak:.1}") };
        painter.text(Pos2::new(area.center().x, bars.bottom() + 6.0), Align2::CENTER_TOP, text, FontId::proportional(12.0), TEXT);
    }
    let mix = params.mix.value();
    painter.text(Pos2::new(mix_bar.left(), mix_bar.top() - 4.0), Align2::LEFT_BOTTOM, "DRY", FontId::proportional(10.0), LABEL);
    painter.text(Pos2::new(mix_bar.right(), mix_bar.top() - 4.0), Align2::RIGHT_BOTTOM, "WET", FontId::proportional(10.0), LABEL);
    painter.rect_filled(mix_bar, 2.0, GRAPH);
    painter.rect_filled(Rect::from_min_max(mix_bar.min, Pos2::new(mix_bar.left() + mix * mix_bar.width(), mix_bar.bottom())), 2.0, ACCENT);
}

/// The three sections of knobs along the bottom.
fn controls(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, params: &ChorusParams, shared: &Shared) {
    let gap = 10.0;
    let cell = (rect.width() - 2.0 * gap) / CELLS;
    let mut left = rect.left();
    let mut section = |cells: f32| {
        let r = Rect::from_min_max(Pos2::new(left, rect.top()), Pos2::new(left + cells * cell, rect.bottom()));
        left = r.right() + gap;
        r
    };
    let mod_rect = section(6.0);
    let delay_rect = section(4.0);
    let out_rect = section(3.0);
    let knob_area = |r: Rect, i: usize| Rect::from_min_size(Pos2::new(r.left() + cell * i as f32, r.top() + 30.0), Vec2::new(cell, 84.0));

    for (r, title) in [(mod_rect, "MODULATION"), (delay_rect, "DELAY"), (out_rect, "OUTPUT")] {
        ui.painter().rect_filled(r, 6.0, PANEL);
        ui.painter().text(r.left_top() + Vec2::new(12.0, 8.0), Align2::LEFT_TOP, title, FontId::proportional(12.0), LABEL);
    }
    let stereo = shared.channels.load(Ordering::Relaxed) > 1;

    let sync = params.sync.value();
    if sync {
        knob(ui, setter, &params.division, "RATE", "The LFO's cycle as a note length at the host's tempo. A bar is four beats", true, 0.0, knob_area(mod_rect, 0));
    } else {
        knob(ui, setter, &params.rate, "RATE", "The LFO's speed in cycles per second", true, 0.0, knob_area(mod_rect, 0));
    }
    knob(ui, setter, &params.depth, "DEPTH", "How far the LFO sweeps each voice's delay, in ms. 0 is a plain delayed copy", true, 0.0, knob_area(mod_rect, 1));
    knob(ui, setter, &params.voices, "VOICES", "How many delayed copies, spread evenly through the LFO's cycle", true, 0.0, knob_area(mod_rect, 2));
    knob(ui, setter, &params.spread, "SPREAD", "How far ahead the right channel's LFO runs of the left's. 180° moves them in opposite directions", stereo, 0.0, knob_area(mod_rect, 3));
    {
        let area = Rect::from_min_max(Pos2::new(mod_rect.left() + cell * 4.0 + 8.0, mod_rect.top() + 34.0), Pos2::new(mod_rect.right() - 12.0, mod_rect.top() + 100.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        child.spacing_mut().item_spacing = Vec2::new(4.0, 8.0);
        let w = area.width();
        if child.add_sized([w, 24.0], egui::Button::selectable(!sync, "Hz")).on_hover_text("A free rate in Hz").clicked() && sync {
            set(setter, &params.sync, false);
        }
        if child
            .add_sized([w, 24.0], egui::Button::selectable(sync, "SYNC"))
            .on_hover_text("Lock the rate to the host's tempo, and the LFO to the song position while it plays")
            .clicked()
            && !sync
        {
            set(setter, &params.sync, true);
        }
    }

    knob(ui, setter, &params.delay, "DELAY", "The shortest delay the voices sweep up from, in ms", true, 0.0, knob_area(delay_rect, 0));
    let zero = params.feedback.preview_normalized(0.0);
    knob(ui, setter, &params.feedback, "FEEDBACK", "Feeds the voices back into the delay, through a high-cut. Negative flips the polarity", true, zero, knob_area(delay_rect, 1));
    knob(ui, setter, &params.low_cut, "LOW CUT", "A high-pass on the chorused sound only, so the low end stays tight and mono. 12 dB/octave, 24 with BBD", true, 0.0, knob_area(delay_rect, 2));
    character_buttons(ui, setter, params, Rect::from_min_max(Pos2::new(delay_rect.left() + cell * 3.0 + 4.0, delay_rect.top() + 34.0), Pos2::new(delay_rect.right() - 12.0, delay_rect.top() + 100.0)));

    let unity = params.width.preview_normalized(1.0);
    knob(ui, setter, &params.width, "WIDTH", "The chorused sound's stereo width. 0% is mono, 200% twice as wide", stereo, unity, knob_area(out_rect, 0));
    knob(ui, setter, &params.mix, "MIX", "The chorused sound against the dry one. 0% is the dry signal untouched", true, 0.0, knob_area(out_rect, 1));
    let zero = params.output.preview_normalized(0.0);
    knob(ui, setter, &params.output, "OUTPUT", "The level after the mix", true, zero, knob_area(out_rect, 2));
}

/// The simple view's knobs, and a note on what the advanced view adds, in orange when a
/// control it hides is shaping the sound.
fn simple_controls(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, params: &ChorusParams, shared: &Shared) {
    let gap = 10.0;
    // The same knob spacing as the advanced view, so knobs don't jump when switching.
    let cell = (rect.width() - 2.0 * gap) / CELLS;
    let mod_rect = Rect::from_min_max(rect.min, Pos2::new(rect.left() + 3.0 * cell, rect.bottom()));
    let out_rect = Rect::from_min_max(Pos2::new(mod_rect.right() + gap, rect.top()), Pos2::new(mod_rect.right() + gap + 2.0 * cell, rect.bottom()));
    let char_rect = Rect::from_min_max(Pos2::new(out_rect.right() + gap, rect.top()), Pos2::new(out_rect.right() + gap + 1.6 * cell, rect.bottom()));
    let note_rect = Rect::from_min_max(Pos2::new(char_rect.right() + gap, rect.top()), rect.max);
    let knob_area = |r: Rect, i: usize| Rect::from_min_size(Pos2::new(r.left() + cell * i as f32, r.top() + 30.0), Vec2::new(cell, 84.0));

    for (r, title) in [(mod_rect, "MODULATION"), (out_rect, "OUTPUT"), (char_rect, "CHARACTER"), (note_rect, "ADVANCED")] {
        ui.painter().rect_filled(r, 6.0, PANEL);
        ui.painter().text(r.left_top() + Vec2::new(12.0, 8.0), Align2::LEFT_TOP, title, FontId::proportional(12.0), LABEL);
    }
    let stereo = shared.channels.load(Ordering::Relaxed) > 1;

    if params.sync.value() {
        knob(ui, setter, &params.division, "RATE", "The LFO's cycle as a note length at the host's tempo. A bar is four beats", true, 0.0, knob_area(mod_rect, 0));
    } else {
        knob(ui, setter, &params.rate, "RATE", "The LFO's speed in cycles per second", true, 0.0, knob_area(mod_rect, 0));
    }
    knob(ui, setter, &params.depth, "DEPTH", "How far the LFO sweeps each voice's delay, in ms. 0 is a plain delayed copy", true, 0.0, knob_area(mod_rect, 1));
    knob(ui, setter, &params.voices, "VOICES", "How many delayed copies, spread evenly through the LFO's cycle", true, 0.0, knob_area(mod_rect, 2));
    let unity = params.width.preview_normalized(1.0);
    knob(ui, setter, &params.width, "WIDTH", "The chorused sound's stereo width. 0% is mono, 200% twice as wide", stereo, unity, knob_area(out_rect, 0));
    knob(ui, setter, &params.mix, "MIX", "The chorused sound against the dry one. 0% is the dry signal untouched", true, 0.0, knob_area(out_rect, 1));
    character_buttons(ui, setter, params, Rect::from_min_max(char_rect.min + Vec2::new(12.0, 34.0), Pos2::new(char_rect.right() - 12.0, char_rect.top() + 100.0)));

    let area = Rect::from_min_max(note_rect.min + Vec2::new(12.0, 34.0), note_rect.max - Vec2::new(12.0, 12.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
    let ui = &mut child;
    ui.spacing_mut().item_spacing = Vec2::new(4.0, 8.0);
    ui.label(RichText::new("Tempo sync, spread, delay, feedback, low cut and output are in the advanced view.").color(DIM));
    let hidden = params.hidden_changes();
    if !hidden.is_empty() {
        let text = format!("Also set in Advanced: {}", hidden.join(", "));
        let label = egui::Label::new(RichText::new(text).color(NEGATIVE)).truncate().sense(Sense::click());
        if ui.add(label).on_hover_text("These controls are hidden here but still shape the sound. Click to show them").clicked() {
            params.advanced_view.store(true, Ordering::Relaxed);
        }
    }
}

/// A knob with its name and value under it. Drag up and down to turn it (hold Shift for fine
/// steps), double-click to reset it. The arc fills from `origin`, a normalized value.
#[allow(clippy::too_many_arguments)]
fn knob<P: Param>(ui: &mut egui::Ui, setter: &ParamSetter, param: &P, label: &str, hover: &str, enabled: bool, origin: f32, area: Rect) {
    let size = 44.0;
    let knob_rect = Rect::from_center_size(Pos2::new(area.center().x, area.top() + size / 2.0), Vec2::splat(size));
    let id = ui.scope_id().with(label);
    let response = ui.interact(knob_rect, id, Sense::click_and_drag()).on_hover_text(hover);
    // A name and value for assistive technology, once a bridge reads egui's tree (ADR 0019).
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, enabled, format!("{}: {param}", label.to_lowercase())));

    if response.double_clicked() {
        set(setter, param, param.default_plain_value());
    } else if response.drag_started() {
        setter.begin_set_parameter(param);
        let start = param.unmodulated_normalized_value();
        ui.data_mut(|d| d.insert_temp(id, start));
    } else if response.dragged() {
        // Accumulate the drag separately, since the parameter rounds to its step size.
        let fine = ui.input(|i| i.modifiers.shift);
        let delta = -response.drag_delta().y / if fine { 1000.0 } else { 200.0 };
        let normalized = ui.data_mut(|d| {
            let value = d.get_temp_mut_or(id, param.unmodulated_normalized_value());
            *value = (*value + delta).clamp(0.0, 1.0);
            *value
        });
        setter.set_parameter_normalized(param, normalized);
    }
    if response.drag_stopped() {
        setter.end_set_parameter(param);
    }
    // With focus (Tab), the arrow keys and Page Up and Down turn the knob (ADR 0019).
    if response.has_focus() {
        let step = param_step(key_step(ui), param.step_count());
        if step != 0.0 {
            setter.begin_set_parameter(param);
            setter.set_parameter_normalized(param, (param.unmodulated_normalized_value() + step).clamp(0.0, 1.0));
            setter.end_set_parameter(param);
        }
    }

    let painter = ui.painter();
    let centre = knob_rect.center();
    let radius = size / 2.0 - 3.0;
    if response.has_focus() {
        painter.circle_stroke(centre, radius + 5.0, Stroke::new(2.0, TEXT));
    }
    let (start, sweep) = (0.75 * PI, 1.5 * PI);
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        (0..=32)
            .map(|i| centre + Vec2::angled(start + sweep * (from + (to - from) * i as f32 / 32.0)) * radius)
            .collect()
    };
    let value = param.unmodulated_normalized_value();
    let accent = if !enabled {
        DISABLED
    } else if value < origin {
        NEGATIVE
    } else {
        ACCENT
    };
    painter.add(Path::line(arc(0.0, 1.0), Stroke::new(4.0, GRID)));
    painter.add(Path::line(arc(origin.min(value), origin.max(value)), Stroke::new(4.0, accent)));
    let hovered = response.hovered() || response.dragged();
    painter.circle_filled(centre, radius - 6.0, Color32::from_gray(if hovered { 70 } else { 55 }));
    let angle = start + sweep * value;
    painter.line_segment(
        [centre + Vec2::angled(angle) * (radius - 14.0), centre + Vec2::angled(angle) * (radius - 7.0)],
        Stroke::new(3.0, if enabled { Color32::WHITE } else { DISABLED }),
    );
    painter.text(
        Pos2::new(area.center().x, knob_rect.bottom() + 5.0),
        Align2::CENTER_TOP,
        label,
        FontId::proportional(12.0),
        if enabled { Color32::from_gray(225) } else { DISABLED },
    );
    painter.text(
        Pos2::new(area.center().x, knob_rect.bottom() + 21.0),
        Align2::CENTER_TOP,
        param.to_string(),
        FontId::proportional(12.0),
        if enabled { LABEL } else { DISABLED },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accessibility::{contrast, delta_e, linear, simulate, smallest_grey_for};

    fn rgb(c: Color32) -> [u8; 3] {
        [c.r(), c.g(), c.b()]
    }

    const PANELS: [Color32; 3] = [BACKGROUND, PANEL, GRAPH];

    #[test]
    fn text_passes_aa_on_every_panel() {
        for (name, fg) in [("DIM", DIM), ("LABEL", LABEL), ("TEXT", TEXT), ("ACCENT", ACCENT), ("NEGATIVE", NEGATIVE)] {
            for bg in PANELS {
                let ratio = contrast(rgb(fg), rgb(bg));
                assert!(ratio >= 4.5, "{name} on {bg:?}: {ratio:.2}");
            }
        }
    }

    #[test]
    fn dim_is_the_smallest_grey_that_passes_aa() {
        // Any lighter and secondary text starts to look like the labels (ADR 0019).
        assert_eq!(smallest_grey_for(4.5, &PANELS.map(rgb)), Some(DIM.r()));
    }

    #[test]
    fn the_voice_colours_stay_apart_under_colour_vision_deficiency() {
        // CIE76 difference of at least 10 for every pair, for normal vision and under full
        // protanopia, deuteranopia and tritanopia. The closest is cyan and green for a
        // tritanope, at about 10.3.
        for i in 0..MAX_VOICES {
            for j in i + 1..MAX_VOICES {
                let (a, b) = (rgb(VOICE[i]), rgb(VOICE[j]));
                assert!(delta_e(linear(a), linear(b)) >= 10.0, "voices {i} and {j}");
                for kind in ["protan", "deutan", "tritan"] {
                    let d = delta_e(simulate(a, kind), simulate(b, kind));
                    assert!(d >= 10.0, "voices {i} and {j}, {kind}: {d:.1}");
                }
            }
        }
    }
}
