use nice_plug::prelude::*;
use nice_plug_egui::EguiEditorState;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

pub mod accessibility;
pub mod analogue;
pub mod chorus;
pub mod delay;
mod editor;
#[cfg(test)]
mod host_tests;
pub mod lfo;
pub mod presets;
pub mod update_check;
pub mod user_presets;

use chorus::{
    BlockSettings, Character, Chorus, Mode, SampleSettings, LOW_CUT_OFF_HZ, MAX_CHANNELS, MAX_DELAY_MS, MAX_DEPTH_MS,
    MAX_FEEDBACK, MAX_VOICES, MIN_DELAY_MS,
};
use lfo::{Division, Rate};

/// The meters' floor, in dB.
pub const FLOOR_DB: f32 = -120.0;

pub fn gain_to_db(gain: f32) -> f32 {
    if gain > 0.0 {
        (20.0 * gain.log10()).max(FLOOR_DB)
    } else {
        FLOOR_DB
    }
}

/// What the audio thread hands to the editor.
pub struct Shared {
    /// The peak of each input and output channel since the editor last read it, in dB. The
    /// editor swaps them back to the floor, so peaks between frames aren't lost.
    pub input_peak: [AtomicF32; MAX_CHANNELS],
    pub output_peak: [AtomicF32; MAX_CHANNELS],
    /// Each voice's delay on each channel at the end of the last block, in ms.
    pub voice_delay: [[AtomicF32; MAX_CHANNELS]; MAX_VOICES],
    /// Each voice's fade (0 when off) and LFO phase on the left channel.
    pub voice_gain: [AtomicF32; MAX_VOICES],
    pub voice_phase: [AtomicF32; MAX_VOICES],
    pub sample_rate: AtomicF32,
    pub channels: AtomicUsize,
    /// The host's tempo, or 0 when it gives none.
    pub tempo: AtomicF32,
    pub playing: AtomicBool,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            input_peak: std::array::from_fn(|_| AtomicF32::new(FLOOR_DB)),
            output_peak: std::array::from_fn(|_| AtomicF32::new(FLOOR_DB)),
            voice_delay: std::array::from_fn(|_| std::array::from_fn(|_| AtomicF32::new(8.0))),
            voice_gain: std::array::from_fn(|_| AtomicF32::new(0.0)),
            voice_phase: std::array::from_fn(|_| AtomicF32::new(0.0)),
            sample_rate: AtomicF32::new(48_000.0),
            channels: AtomicUsize::new(2),
            tempo: AtomicF32::new(0.0),
            playing: AtomicBool::new(false),
        }
    }
}

fn store_max(atomic: &AtomicF32, value: f32) {
    if value > atomic.load(Ordering::Relaxed) {
        atomic.store(value, Ordering::Relaxed);
    }
}

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeParam {
    #[id = "classic"]
    #[name = "Classic"]
    Classic,
    #[id = "ensemble"]
    #[name = "Ensemble"]
    Ensemble,
    #[id = "lush"]
    #[name = "Lush"]
    Lush,
}

impl ModeParam {
    pub fn mode(self) -> Mode {
        match self {
            Self::Classic => Mode::Classic,
            Self::Ensemble => Mode::Ensemble,
            Self::Lush => Mode::Lush,
        }
    }
}

/// What carries the voices (ADR 0020). A new parameter, so a session saved before it loads as
/// Clean, the only sound those versions had.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharacterParam {
    #[id = "clean"]
    #[name = "Clean"]
    Clean,
    #[id = "bbd"]
    #[name = "Bucket brigade"]
    BucketBrigade,
}

impl CharacterParam {
    pub fn character(self) -> Character {
        match self {
            Self::Clean => Character::Clean,
            Self::BucketBrigade => Character::BucketBrigade,
        }
    }
}

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DivisionParam {
    #[id = "8bar"]
    #[name = "8 bars"]
    Bars8,
    #[id = "4bar"]
    #[name = "4 bars"]
    Bars4,
    #[id = "2bar"]
    #[name = "2 bars"]
    Bars2,
    #[id = "1bar"]
    #[name = "1 bar"]
    Bar1,
    #[id = "2d"]
    #[name = "1/2 dotted"]
    HalfDotted,
    #[id = "2"]
    #[name = "1/2"]
    Half,
    #[id = "2t"]
    #[name = "1/2 triplet"]
    HalfTriplet,
    #[id = "4d"]
    #[name = "1/4 dotted"]
    QuarterDotted,
    #[id = "4"]
    #[name = "1/4"]
    Quarter,
    #[id = "4t"]
    #[name = "1/4 triplet"]
    QuarterTriplet,
    #[id = "8d"]
    #[name = "1/8 dotted"]
    EighthDotted,
    #[id = "8"]
    #[name = "1/8"]
    Eighth,
    #[id = "8t"]
    #[name = "1/8 triplet"]
    EighthTriplet,
    #[id = "16d"]
    #[name = "1/16 dotted"]
    SixteenthDotted,
    #[id = "16"]
    #[name = "1/16"]
    Sixteenth,
    #[id = "16t"]
    #[name = "1/16 triplet"]
    SixteenthTriplet,
    #[id = "32d"]
    #[name = "1/32 dotted"]
    ThirtySecondDotted,
    #[id = "32"]
    #[name = "1/32"]
    ThirtySecond,
    #[id = "32t"]
    #[name = "1/32 triplet"]
    ThirtySecondTriplet,
}

impl DivisionParam {
    pub fn division(self) -> Division {
        use DivisionParam as D;
        match self {
            D::Bars8 => Division::Bars8,
            D::Bars4 => Division::Bars4,
            D::Bars2 => Division::Bars2,
            D::Bar1 => Division::Bar1,
            D::HalfDotted => Division::HalfDotted,
            D::Half => Division::Half,
            D::HalfTriplet => Division::HalfTriplet,
            D::QuarterDotted => Division::QuarterDotted,
            D::Quarter => Division::Quarter,
            D::QuarterTriplet => Division::QuarterTriplet,
            D::EighthDotted => Division::EighthDotted,
            D::Eighth => Division::Eighth,
            D::EighthTriplet => Division::EighthTriplet,
            D::SixteenthDotted => Division::SixteenthDotted,
            D::Sixteenth => Division::Sixteenth,
            D::SixteenthTriplet => Division::SixteenthTriplet,
            D::ThirtySecondDotted => Division::ThirtySecondDotted,
            D::ThirtySecond => Division::ThirtySecond,
            D::ThirtySecondTriplet => Division::ThirtySecondTriplet,
        }
    }
}

#[derive(Params)]
pub struct ChorusParams {
    /// Whether the editor shows every control or only the main ones (ADR 0013). Saved with
    /// the session but not a parameter: it changes nothing in the sound.
    #[persist = "advanced_view"]
    pub advanced_view: Arc<AtomicBool>,
    /// The name of the user preset the editor last loaded or saved, or empty for none. Saved
    /// with the session, not a parameter (ADR 0014).
    #[persist = "user-preset"]
    pub user_preset: Arc<RwLock<String>>,
    #[id = "mode"]
    pub mode: EnumParam<ModeParam>,
    #[id = "voices"]
    pub voices: IntParam,
    /// Lock the LFO's rate to the host's tempo instead of Hz.
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "division"]
    pub division: EnumParam<DivisionParam>,
    /// How far the LFO sweeps the delay, in ms.
    #[id = "depth"]
    pub depth: FloatParam,
    /// The shortest delay, in ms.
    #[id = "delay"]
    pub delay: FloatParam,
    /// How far ahead the right channel's LFO runs, in degrees.
    #[id = "spread"]
    pub spread: FloatParam,
    #[id = "feedback"]
    pub feedback: FloatParam,
    /// The wet signal's low cut.
    #[id = "low_cut"]
    pub low_cut: FloatParam,
    /// The wet signal's stereo width.
    #[id = "width"]
    pub width: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "output"]
    pub output: FloatParam,
    /// The clean delay line or a bucket brigade (ADR 0020).
    #[id = "character"]
    pub character: EnumParam<CharacterParam>,
}

pub fn hz_to_string(v: f32) -> String {
    if v >= 1000.0 {
        format!("{:.2} kHz", v / 1000.0)
    } else if v >= 100.0 {
        format!("{v:.0} Hz")
    } else {
        format!("{v:.1} Hz")
    }
}

/// "Off" for anything that would print as 20.0 Hz, so the text parses back to the same value
/// (clap-validator's `param-conversions` round-trips it).
fn low_cut_to_string(v: f32) -> String {
    if v < LOW_CUT_OFF_HZ + 0.06 { "Off".to_owned() } else { hz_to_string(v) }
}

fn string_to_hz(text: &str) -> Option<f32> {
    let t = text.trim().to_lowercase();
    if t == "off" {
        return Some(LOW_CUT_OFF_HZ);
    }
    if let Some(k) = t.strip_suffix("khz").or_else(|| t.strip_suffix('k')) {
        return k.trim().parse::<f32>().ok().map(|v| v * 1000.0);
    }
    t.trim_end_matches("hz").trim().parse().ok()
}

fn ms_to_string(v: f32) -> String {
    if v < 10.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.1}")
    }
}

fn percent(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min, max })
        .with_smoother(SmoothingStyle::Linear(30.0))
        .with_unit("%")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

impl Default for ChorusParams {
    fn default() -> Self {
        Self {
            advanced_view: Arc::new(AtomicBool::new(false)),
            user_preset: Arc::new(RwLock::new(String::new())),
            mode: EnumParam::new("Mode", ModeParam::Classic),
            voices: IntParam::new("Voices", 2, IntRange::Linear { min: 1, max: MAX_VOICES as i32 }),
            sync: BoolParam::new("Sync", false),
            rate: FloatParam::new("Rate", 0.8, FloatRange::Skewed { min: 0.02, max: 10.0, factor: FloatRange::skew_factor(-2.0) })
                .with_unit(" Hz")
                .with_value_to_string(Arc::new(|v| if v < 1.0 { format!("{v:.3}") } else { format!("{v:.2}") })),
            division: EnumParam::new("Sync rate", DivisionParam::Bar1),
            depth: FloatParam::new("Depth", 2.5, FloatRange::Skewed { min: 0.0, max: MAX_DEPTH_MS, factor: FloatRange::skew_factor(-1.0) })
                .with_smoother(SmoothingStyle::Linear(50.0))
                .with_unit(" ms")
                .with_value_to_string(Arc::new(ms_to_string)),
            delay: FloatParam::new("Delay", 8.0, FloatRange::Skewed { min: MIN_DELAY_MS, max: MAX_DELAY_MS, factor: FloatRange::skew_factor(-1.0) })
                .with_smoother(SmoothingStyle::Linear(80.0))
                .with_unit(" ms")
                .with_value_to_string(Arc::new(ms_to_string)),
            spread: FloatParam::new("Spread", 90.0, FloatRange::Linear { min: 0.0, max: 180.0 })
                .with_step_size(1.0)
                .with_unit("°"),
            feedback: percent("Feedback", 0.0, -MAX_FEEDBACK, MAX_FEEDBACK),
            low_cut: FloatParam::new(
                "Low cut",
                100.0,
                FloatRange::Skewed { min: LOW_CUT_OFF_HZ, max: 1_000.0, factor: FloatRange::skew_factor(-1.5) },
            )
            .with_smoother(SmoothingStyle::Logarithmic(30.0))
            .with_value_to_string(Arc::new(low_cut_to_string))
            .with_string_to_value(Arc::new(string_to_hz)),
            width: percent("Width", 1.0, 0.0, 2.0),
            mix: percent("Mix", 0.5, 0.0, 1.0),
            output: FloatParam::new("Output", 0.0, FloatRange::Linear { min: -24.0, max: 12.0 })
                .with_smoother(SmoothingStyle::Linear(30.0))
                .with_step_size(0.1)
                .with_unit(" dB"),
            character: EnumParam::new("Character", CharacterParam::Clean),
        }
    }
}

impl ChorusParams {
    /// The names of the controls only the advanced view shows that are away from their
    /// defaults, so the simple view can say that something it hides is shaping the sound.
    /// The simple view's Rate knob turns into the note length while Sync is on, so the note
    /// length is never hidden, and the Hz rate does nothing then.
    pub fn hidden_changes(&self) -> Vec<&'static str> {
        fn changed<P: Param>(param: &P) -> bool {
            param.unmodulated_normalized_value() != param.default_normalized_value()
        }
        [
            ("Sync", changed(&self.sync)),
            ("Spread", changed(&self.spread)),
            ("Delay", changed(&self.delay)),
            ("Feedback", changed(&self.feedback)),
            ("Low cut", changed(&self.low_cut)),
            ("Output", changed(&self.output)),
        ]
        .into_iter()
        .filter_map(|(name, changed)| changed.then_some(name))
        .collect()
    }

    pub fn lfo_rate(&self) -> Rate {
        if self.sync.value() {
            Rate::Sync(self.division.value().division())
        } else {
            Rate::Hz(self.rate.value())
        }
    }

    pub fn block_settings(&self) -> BlockSettings {
        BlockSettings {
            mode: self.mode.value().mode(),
            voices: self.voices.value().clamp(1, MAX_VOICES as i32) as usize,
            rate: self.lfo_rate(),
            spread: self.spread.value() / 360.0,
            character: self.character.value().character(),
        }
    }

    /// The smoothed settings for the next sample, advancing every smoother by one.
    fn next_sample_settings(&self) -> SampleSettings {
        SampleSettings {
            delay_ms: self.delay.smoothed.next(),
            depth_ms: self.depth.smoothed.next(),
            feedback: self.feedback.smoothed.next(),
            low_cut_hz: self.low_cut.smoothed.next(),
            width: self.width.smoothed.next(),
            mix: self.mix.smoothed.next(),
            output_gain: util::db_to_gain(self.output.smoothed.next()),
        }
    }
}

pub struct OpenChorus {
    params: Arc<ChorusParams>,
    editor_state: Arc<EguiEditorState>,
    shared: Arc<Shared>,
    /// Created in `activate()`, once the sample rate is known.
    engine: Option<Chorus>,
}

impl Default for OpenChorus {
    fn default() -> Self {
        Self {
            params: Arc::new(ChorusParams::default()),
            editor_state: editor::default_state(),
            shared: Arc::new(Shared::default()),
            engine: None,
        }
    }
}

const fn layout(channels: u32) -> AudioIOLayout {
    AudioIOLayout {
        main_input_channels: NonZeroU32::new(channels),
        main_output_channels: NonZeroU32::new(channels),
        names: PortNames { layout: None, main_input: Some("Input"), main_output: Some("Output"), aux_inputs: &[], aux_outputs: &[] },
        ..AudioIOLayout::const_default()
    }
}

impl Plugin for OpenChorus {
    const NAME: &'static str = "Open Chorus";
    const VENDOR: &'static str = "hamelatoire";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[layout(2), layout(1)];

    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type Editor = editor::Editor;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        editor::create(self.editor_state.clone(), self.params.clone(), self.shared.clone())
    }

    fn activate(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl ActivateContext<Self>,
    ) -> bool {
        // The dry signal is never delayed, so there's no latency to report (ADR 0004). This is
        // the only place the latency is set: CLAP 1.2 allows a change only from `activate`, and
        // no parameter, the character included, changes it (ADR 0017).
        context.set_latency_samples(0);
        self.engine = Some(Chorus::new(buffer_config.sample_rate));
        self.shared.sample_rate.store(buffer_config.sample_rate, Ordering::Relaxed);
        let channels = audio_io_layout.main_output_channels.map_or(2, |c| c.get() as usize);
        self.shared.channels.store(channels.min(MAX_CHANNELS), Ordering::Relaxed);
        true
    }

    fn reset(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            engine.reset();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let Some(engine) = self.engine.as_mut() else {
            return ProcessStatus::Normal;
        };
        let params = &*self.params;
        let shared = &*self.shared;

        let transport = context.transport();
        let host = lfo::Transport { playing: transport.playing, tempo: transport.tempo, pos_beats: transport.pos_beats() };
        shared.tempo.store(host.tempo.unwrap_or(0.0) as f32, Ordering::Relaxed);
        shared.playing.store(host.playing, Ordering::Relaxed);
        engine.set_block(&params.block_settings(), &host);

        let mut input = [0.0; MAX_CHANNELS];
        let mut output = [0.0; MAX_CHANNELS];
        let mut in_peak = [0.0f32; MAX_CHANNELS];
        let mut out_peak = [0.0f32; MAX_CHANNELS];
        let mut frame = None;
        for mut samples in buffer.iter_samples() {
            let settings = params.next_sample_settings();
            let channels = samples.len().min(MAX_CHANNELS);
            for c in 0..channels {
                input[c] = samples.get_mut(c).copied().unwrap_or(0.0);
                in_peak[c] = in_peak[c].max(input[c].abs());
            }
            frame = Some(engine.process(&settings, &input[..channels], &mut output[..channels]));
            for c in 0..channels {
                if let Some(sample) = samples.get_mut(c) {
                    *sample = output[c];
                }
                out_peak[c] = out_peak[c].max(output[c].abs());
            }
        }

        for c in 0..MAX_CHANNELS {
            store_max(&shared.input_peak[c], gain_to_db(in_peak[c]));
            store_max(&shared.output_peak[c], gain_to_db(out_peak[c]));
        }
        if let Some(frame) = frame {
            for v in 0..MAX_VOICES {
                for c in 0..MAX_CHANNELS {
                    shared.voice_delay[v][c].store(frame.delay_ms[v][c], Ordering::Relaxed);
                }
                shared.voice_gain[v].store(frame.gain[v], Ordering::Relaxed);
                shared.voice_phase[v].store(frame.phase[v], Ordering::Relaxed);
            }
        }
        ProcessStatus::Normal
    }
}

impl ClapPlugin for OpenChorus {
    const CLAP_ID: &'static str = "com.hamelatoire.chorus";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("A stereo chorus with one to four modulated voices, tempo sync, feedback and width");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Chorus,
        ClapFeature::Mono,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for OpenChorus {
    const VST3_CLASS_ID: [u8; 16] = *b"HamelatoireChrs_";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Modulation];
}

nice_export_clap!(OpenChorus);
nice_export_vst3!(OpenChorus);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hz_text_round_trips() {
        assert_eq!(hz_to_string(800.0), "800 Hz");
        assert_eq!(hz_to_string(45.0), "45.0 Hz");
        assert_eq!(string_to_hz("off"), Some(LOW_CUT_OFF_HZ));
        assert_eq!(string_to_hz("2k"), Some(2000.0));
        assert_eq!(string_to_hz("150 Hz"), Some(150.0));
    }

    #[test]
    fn low_cut_text_round_trips_near_off() {
        for i in 0..2000 {
            let v = LOW_CUT_OFF_HZ + i as f32 * 0.005;
            let text = low_cut_to_string(v);
            let back = string_to_hz(&text).unwrap();
            assert_eq!(low_cut_to_string(back), text, "{v} -> {text} -> {back}");
        }
    }

    #[test]
    fn every_division_param_maps_to_its_division() {
        for i in 0..DivisionParam::variants().len() {
            assert!(DivisionParam::from_index(i).division().beats() > 0.0);
        }
        assert_eq!(DivisionParam::EighthTriplet.division(), Division::EighthTriplet);
    }

    #[test]
    fn defaults() {
        let params = ChorusParams::default();
        assert_eq!(params.lfo_rate(), Rate::Hz(0.8));
        let block = params.block_settings();
        assert_eq!(block.voices, 2);
        assert_eq!(block.spread, 0.25);
        assert_eq!(params.feedback.value(), 0.0);
        assert_eq!(params.output.value(), 0.0);
    }

    /// Sets every parameter a preset gives a value straight, as a host loading it would.
    fn load_preset(params: &ChorusParams, preset: &presets::Preset) {
        for (id, ptr, _) in params.param_map() {
            unsafe {
                if let Some(t) = preset.target(&id, ptr) {
                    ptr._internal_set_normalized_value(t);
                }
            }
        }
    }

    fn set_plain<P: Param>(param: &P, plain: P::Plain) {
        let ptr = param.as_ptr();
        unsafe { ptr._internal_set_normalized_value(param.preview_normalized(plain)) };
    }

    #[test]
    fn simple_view_flags_hidden_controls_that_shape_the_sound() {
        let params = ChorusParams::default();
        assert!(params.hidden_changes().is_empty());
        set_plain(&params.feedback, 0.3);
        set_plain(&params.sync, true);
        assert_eq!(params.hidden_changes(), ["Sync", "Feedback"]);
        // Controls the simple view shows don't count, the synced note length included.
        set_plain(&params.depth, 5.0);
        set_plain(&params.mix, 0.8);
        set_plain(&params.division, DivisionParam::Quarter);
        assert_eq!(params.hidden_changes().len(), 2);
    }

    #[test]
    fn the_view_is_saved_with_the_session() {
        let params = ChorusParams::default();
        params.advanced_view.store(true, Ordering::Relaxed);
        let saved = params.serialize_fields();
        let loaded = ChorusParams::default();
        assert!(!loaded.advanced_view.load(Ordering::Relaxed));
        loaded.deserialize_fields(&saved);
        assert!(loaded.advanced_view.load(Ordering::Relaxed));
    }

    #[test]
    fn nan_free_through_every_preset() {
        for preset in &presets::PRESETS {
            let params = ChorusParams::default();
            load_preset(&params, preset);
            let s = SampleSettings {
                delay_ms: params.delay.value(),
                depth_ms: params.depth.value(),
                feedback: params.feedback.value(),
                low_cut_hz: params.low_cut.value(),
                width: params.width.value(),
                mix: params.mix.value(),
                output_gain: util::db_to_gain(params.output.value()),
            };
            let mut engine = Chorus::new(48_000.0);
            let transport = lfo::Transport { playing: true, tempo: Some(120.0), pos_beats: Some(0.0) };
            engine.set_block(&params.block_settings(), &transport);
            let mut state = 1u32;
            let mut heard = false;
            for i in 0..96_000 {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let x = if i < 48_000 { (state >> 8) as f32 / (1u32 << 24) as f32 - 0.5 } else { 0.0 };
                let mut y = [0.0; 2];
                engine.process(&s, &[x, -x], &mut y);
                for v in y {
                    assert!(v.is_finite() && (v == 0.0 || v.abs() >= f32::MIN_POSITIVE), "{}: {v:e} at {i}", preset.name);
                    heard |= v != 0.0;
                }
            }
            assert!(heard, "{}", preset.name);
        }
    }

    #[test]
    fn presets_name_real_parameters_in_range() {
        let params = ChorusParams::default();
        let map = params.param_map();
        let names: Vec<_> = presets::PRESETS.iter().map(|p| p.name).collect();
        let unique: std::collections::BTreeSet<_> = names.iter().collect();
        assert_eq!(names.len(), unique.len(), "{names:?}");
        for preset in &presets::PRESETS {
            for &(id, plain) in preset.values {
                assert!(!presets::KEPT.contains(&id), "{}: sets kept parameter {id}", preset.name);
                let (_, ptr, _) =
                    map.iter().find(|(i, _, _)| i == id).unwrap_or_else(|| panic!("{}: no parameter {id}", preset.name));
                let back = unsafe { ptr.preview_plain(ptr.preview_normalized(plain)) };
                assert!((back - plain).abs() <= plain.abs() * 1e-3 + 1e-3, "{}: {id} = {plain} comes back as {back}", preset.name);
            }
        }
    }

    #[test]
    fn an_applied_preset_is_recognised_until_a_knob_moves() {
        let params = ChorusParams::default();
        assert!(presets::current(&params).is_none());
        for preset in &presets::PRESETS {
            load_preset(&params, preset);
            assert_eq!(presets::current(&params).map(|p| p.name), Some(preset.name));
            // The output level doesn't count.
            set_plain(&params.output, -6.0);
            assert_eq!(presets::current(&params).map(|p| p.name), Some(preset.name));
        }
        set_plain(&params.depth, 9.5);
        assert!(presets::current(&params).is_none());
    }

    #[test]
    fn unity_output_gain_is_exact() {
        // Mix 0 is only bit-transparent if 0 dB is exactly 1.
        assert_eq!(util::db_to_gain(0.0), 1.0);
    }
}
