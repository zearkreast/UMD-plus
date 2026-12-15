//! Turning a user's choice into a concrete set of streams.
//!
//! This is where "Best quality" stops being a word and becomes specific
//! formats. It is pure: metadata and a request go in, a plan comes out, and no
//! network or filesystem is involved -- which is what makes it straightforward
//! to test the selection rules directly.

use crate::error::{AppError, AppResult};
use crate::model::{
    DownloadMode, DownloadRequest, FormatKind, MediaFormat, MediaMetadata, QualityPreference,
    WatermarkPreference, WatermarkSupport,
};
use crate::providers::engine;

/// The slice of a source a fetch keeps, in seconds from its start.
///
/// Not [`crate::model::EditSegment`], although the two hold the same two
/// numbers: a segment is a mark the user is still moving on a file they have
/// open, and this is a decision already taken about a file that does not exist
/// yet. Nothing here is ever edited.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeptRange {
    pub start_sec: f64,
    pub end_sec: f64,
}

impl KeptRange {
    pub fn length(self) -> f64 {
        self.end_sec - self.start_sec
    }
}

#[derive(Debug, Clone)]
pub struct DownloadPlan {
    pub video: Option<MediaFormat>,
    pub audio: Option<MediaFormat>,
    pub image: Option<MediaFormat>,
    /// Two streams that FFmpeg has to interleave into one file.
    pub needs_merge: bool,
    /// At least one chosen stream is segmented, so the engine downloads it.
    pub needs_engine: bool,
    /// Format expression handed to the engine when it does the downloading.
    pub engine_selector: Option<String>,
    /// Extension of the finished file.
    pub container: String,
    /// Re-encode or repackage requested by the user, e.g. m4a -> mp3.
    pub convert_to: Option<String>,
    /// Short label for the queue card: "1080p - MP4".
    pub label: String,
    pub quality_label: String,
    pub estimated_bytes: Option<u64>,
    /// The piece of the source that is actually wanted. `None` is the ordinary
    /// download: all of it.
    pub kept_range: Option<KeptRange>,
}

impl DownloadPlan {
    /// The stream that carries the bulk of the bytes, used for stage naming.
    pub fn primary(&self) -> Option<&MediaFormat> {
        self.video.as_ref().or(self.image.as_ref()).or(self.audio.as_ref())
    }

    /// The sound is taken out of a rendition that carries a picture of its
    /// own, and only the sound is wanted from it.
    ///
    /// The shape TikTok made common: its sharpest picture is published with no
    /// sound, and its sound is never published apart -- the only sound there is
    /// sits inside a lower-resolution rendition. Whoever puts the two together
    /// has to keep that rendition's sound and nothing else. The engine, left to
    /// itself, keeps neither: asked for `V+M` it quietly drops `M` as a second
    /// picture and delivers the silent file this exists to prevent.
    pub fn sound_from_muxed(&self) -> bool {
        self.video.is_some() && self.audio.as_ref().is_some_and(|audio| audio.has_video)
    }

    /// Format expression that describes this plan to the engine.
    ///
    /// [`Self::engine_selector`] is only set when the engine was always going
    /// to do the downloading. This rebuilds the same expression from the chosen
    /// streams, for when the native transfer has to hand the work over.
    pub fn selector_for_engine(&self) -> String {
        if let Some(selector) = &self.engine_selector {
            return selector.clone();
        }
        match (&self.video, &self.audio, &self.image) {
            (Some(video), Some(audio), _) => format!("{}+{}", video.id, audio.id),
            (Some(video), None, _) => video.id.clone(),
            (None, Some(audio), _) => audio.id.clone(),
            (None, None, Some(image)) => image.id.clone(),
            (None, None, None) => "best".to_string(),
        }
    }

    /// Whether the streams this plan actually chose can be handed over a piece
    /// at a time.
    ///
    /// Asked of the choice rather than of the link, because the link's own
    /// answer cannot know it: a source can publish a progressive MP4 and a DASH
    /// rendition of the same film, and which of them is fetched is settled
    /// here. Every chosen stream has to be seekable, not merely one of them --
    /// a rendition whose picture and sound arrive separately is cut in one pass
    /// over both, and one unseekable half sinks it.
    ///
    /// Deliberately not [`engine::is_segmented`], which answers this question
    /// backwards: a plain progressive file over https is the best case there
    /// is, and that function calls it a refusal. A picture is not a refusal
    /// either -- it is simply not something a length can be taken out of.
    pub fn supports_range(&self) -> bool {
        if self.image.is_some() {
            return false;
        }
        let chosen: Vec<&MediaFormat> = [self.video.as_ref(), self.audio.as_ref()]
            .into_iter()
            .flatten()
            .collect();
        !chosen.is_empty()
            && chosen.iter().all(|format| {
                format.kind != FormatKind::Image && engine::is_seekable(&format.protocol)
            })
    }

    /// Keep only `range`, and say what that costs rather than what the whole
    /// stream would.
    ///
    /// Every size a source reports is the size of all of it. Left alone, a ten
    /// second cut out of a ten minute video announces itself at fifty times its
    /// weight, which on a metered connection is the difference between a figure
    /// someone acts on and one they learn to ignore. The scaled figure is a
    /// floor rather than a promise: a cut that has to begin on a keyframe
    /// carries the run-up to it as well.
    pub fn keep_range(&mut self, range: KeptRange, duration_sec: Option<f64>) {
        self.kept_range = Some(range);

        let Some(duration) = duration_sec.filter(|value| value.is_finite() && *value > 0.0) else {
            // Nothing to take a fraction of. The whole-stream figure stands as
            // the ceiling it has always been, which is worth more than one
            // invented from a duration the source never gave.
            return;
        };
        let share = (range.length() / duration).clamp(0.0, 1.0);
        self.estimated_bytes = self
            .estimated_bytes
            .map(|bytes| ((bytes as f64) * share).round() as u64);
    }

    /// Number of steps the progress readout will walk through.
    ///
    /// When the engine performs the download it fetches every stream and does
    /// any merge inside a single opaque step, so counting the streams
    /// separately would leave the UI stuck on "1 of 3" for the whole transfer.
    pub fn stage_count(&self) -> u32 {
        if self.needs_engine {
            return 1 + u32::from(self.convert_to.is_some());
        }
        let streams = u32::from(self.video.is_some())
            + u32::from(self.audio.is_some())
            + u32::from(self.image.is_some());
        streams.max(1) + u32::from(self.needs_merge || self.convert_to.is_some())
    }
}

/// Whether `container` can carry `codec` as a plain stream copy.
///
/// Only the two strict containers are described. Matroska takes anything, and
/// an unrecognised container is left to FFmpeg to accept or refuse -- claiming
/// to know better would only block a merge that would have worked.
pub fn container_holds_video(container: &str, codec: &str) -> bool {
    if container == "gif" {
        return false;
    }
    let codec = codec.trim().to_ascii_lowercase();
    if codec == "gif" {
        return false;
    }
    if codec.is_empty() {
        return true;
    }
    let starts_with_any = |families: &[&str]| families.iter().any(|f| codec.starts_with(f));
    match container {
        "webm" => starts_with_any(&["vp8", "vp08", "vp9", "vp09", "av1", "av01"]),
        "mp4" | "m4v" | "mov" => {
            starts_with_any(&["avc", "h264", "h.264", "hev", "hvc", "h265", "av1", "av01", "mp4v"])
        }
        _ => true,
    }
}

pub fn container_holds_audio(container: &str, codec: &str) -> bool {
    if container == "gif" {
        return false;
    }
    let codec = codec.trim().to_ascii_lowercase();
    if codec.is_empty() {
        return true;
    }
    let starts_with_any = |families: &[&str]| families.iter().any(|f| codec.starts_with(f));
    match container {
        "webm" => starts_with_any(&["opus", "vorbis"]),
        "mp4" | "m4v" | "mov" => {
            starts_with_any(&["mp4a", "aac", "alac", "mp3", "ac-3", "ac3", "ec-3"])
        }
        _ => true,
    }
}

/// The container that can hold this codec pair without re-encoding either of
/// them.
///
/// Both codecs have to be considered together. WebM accepts only VP8/VP9/AV1
/// video alongside Opus or Vorbis audio, so a VP9 video merged with an AAC
/// track -- an everyday pairing -- is not a WebM file, and FFmpeg refuses that
/// merge outright rather than converting. Matroska is the honest answer
/// whenever the two streams share no container: it takes any pair, still as a
/// stream copy.
fn default_container(video: Option<&MediaFormat>, audio: Option<&MediaFormat>) -> String {
    match (video, audio) {
        (Some(v), audio) => {
            let vcodec = v.vcodec.as_deref().unwrap_or("").to_ascii_lowercase();
            // Whatever audio actually ends up in the file: the separate stream
            // when one is being merged in, otherwise the video's own track.
            let acodec = audio
                .and_then(|a| a.acodec.as_deref())
                .or(v.acodec.as_deref())
                .unwrap_or("")
                .to_ascii_lowercase();

            // Nothing is being merged, so the stream arrives in the container
            // the source already chose for it. Renaming it would only add a
            // pointless remux pass.
            if audio.is_none() && !v.container.is_empty() {
                return v.container.clone();
            }

            let fits = |container: &str| {
                container_holds_video(container, &vcodec) && container_holds_audio(container, &acodec)
            };

            // An unreported video codec cannot be claimed as WebM-compatible;
            // MP4 is the safer guess for an unknown pairing.
            if !vcodec.is_empty() && fits("webm") {
                "webm".to_string()
            } else if fits("mp4") {
                "mp4".to_string()
            } else {
                "mkv".to_string()
            }
        }
        (None, Some(a)) => a.container.clone(),
        (None, None) => "bin".to_string(),
    }
}

fn watermark_allows(format: &MediaFormat, preference: WatermarkPreference) -> bool {
    match preference {
        WatermarkPreference::Any => true,
        // `None` means the source did not say. Excluding those would reject
        // every platform that simply does not watermark, so unknown passes.
        WatermarkPreference::CleanOnly => format.watermarked != Some(true),
    }
}

/// The plan for everything a download request asks for.
pub fn for_request(metadata: &MediaMetadata, request: &DownloadRequest) -> AppResult<DownloadPlan> {
    build_in(
        metadata,
        request.mode,
        request.quality,
        request.video_format_id.as_deref(),
        request.audio_format_id.as_deref(),
        request.container.as_deref(),
        request.watermark,
        request.audio_language.as_deref(),
    )
}

/// The plan for these choices, with the sound in its original language.
pub fn build(
    metadata: &MediaMetadata,
    mode: DownloadMode,
    quality: QualityPreference,
    video_format_id: Option<&str>,
    audio_format_id: Option<&str>,
    requested_container: Option<&str>,
    watermark: WatermarkPreference,
) -> AppResult<DownloadPlan> {
    build_in(
        metadata,
        mode,
        quality,
        video_format_id,
        audio_format_id,
        requested_container,
        watermark,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_in(
    metadata: &MediaMetadata,
    mode: DownloadMode,
    quality: QualityPreference,
    video_format_id: Option<&str>,
    audio_format_id: Option<&str>,
    requested_container: Option<&str>,
    watermark: WatermarkPreference,
    audio_language: Option<&str>,
) -> AppResult<DownloadPlan> {
    if watermark == WatermarkPreference::CleanOnly
        && metadata.watermark_support == WatermarkSupport::WatermarkedOnly
    {
        return Err(AppError::Unsupported(
            "this source only publishes a watermarked rendition".into(),
        ));
    }

    let allowed: Vec<&MediaFormat> = metadata
        .formats
        .iter()
        .filter(|format| watermark_allows(format, watermark))
        .collect();
    let allowed = in_language(allowed, audio_language);

    if allowed.is_empty() {
        return Err(AppError::Unsupported(
            "no stream matches the selected options".into(),
        ));
    }

    // The options were chosen for one piece of media and may be applied to
    // another: every item of a gallery is queued with the choices made for the
    // first. A video among photos is still downloaded as a video, and a
    // container or stream picked for one kind means nothing for the other.
    let effective = effective_mode(mode, &allowed);
    let (requested_container, video_format_id, audio_format_id) = if effective == mode {
        (requested_container, video_format_id, audio_format_id)
    } else {
        (None, None, None)
    };

    match effective {
        DownloadMode::Image => build_image(&allowed, requested_container),
        DownloadMode::Audio => build_audio(&allowed, quality, audio_format_id, requested_container),
        DownloadMode::Video => build_video(
            &allowed,
            quality,
            video_format_id,
            audio_format_id,
            requested_container,
        ),
    }
}

/// Of sound tracks offered in several languages, those in the one wanted: the
/// language asked for, or else the one the source ranks first, which is the
/// original.
///
/// Without this a dubbed video is a lottery. Every dub is offered at much the
/// same bitrate, the highest bitrate wins every other comparison here, and
/// which language that turns out to be is an accident of encoding: measured on
/// a Japanese series with ten dubs, it was the Hindi one.
fn in_language<'a>(formats: Vec<&'a MediaFormat>, wanted: Option<&str>) -> Vec<&'a MediaFormat> {
    let sound: Vec<&MediaFormat> = formats
        .iter()
        .filter(|format| format.kind == FormatKind::Audio)
        .copied()
        .collect();
    let mut languages: Vec<&str> = sound.iter().filter_map(|format| format.language.as_deref()).collect();
    languages.sort_unstable();
    languages.dedup();
    if languages.len() < 2 {
        return formats;
    }

    let keep: Box<dyn Fn(&MediaFormat) -> bool> = match wanted.filter(|language| languages.contains(language)) {
        Some(language) => {
            let language = language.to_string();
            Box::new(move |format| format.language.as_deref() == Some(language.as_str()))
        }
        None => match sound.iter().filter_map(|format| format.language_preference).max() {
            Some(top) => Box::new(move |format| format.language_preference == Some(top)),
            None => return formats,
        },
    };
    formats
        .into_iter()
        .filter(|format| format.kind != FormatKind::Audio || keep(format))
        .collect()
}

/// The requested mode when the media offers it, otherwise what the media is:
/// a video first, then a picture, then sound.
fn effective_mode(requested: DownloadMode, allowed: &[&MediaFormat]) -> DownloadMode {
    let has_video = allowed.iter().any(|format| format.has_video);
    let has_audio = allowed.iter().any(|format| format.has_audio);
    let has_image = allowed.iter().any(|format| format.kind == FormatKind::Image);

    let offered = match requested {
        DownloadMode::Video => has_video,
        DownloadMode::Audio => has_audio,
        DownloadMode::Image => has_image,
    };
    if offered {
        requested
    } else if has_video {
        DownloadMode::Video
    } else if has_image {
        DownloadMode::Image
    } else if has_audio {
        DownloadMode::Audio
    } else {
        requested
    }
}

fn build_image(allowed: &[&MediaFormat], requested_container: Option<&str>) -> AppResult<DownloadPlan> {
    let image = allowed
        .iter()
        .filter(|format| format.kind == FormatKind::Image)
        .max_by_key(|format| format.pixels())
        .copied()
        .ok_or_else(|| AppError::Unsupported("no image stream was offered".into()))?;

    let source_container = image.container.clone();
    let container = requested_container.unwrap_or(&source_container).to_string();
    let convert_to = (container != source_container).then(|| container.clone());

    Ok(DownloadPlan {
        quality_label: image.quality_label.clone(),
        label: format!("{} - {}", image.quality_label, container.to_uppercase()),
        estimated_bytes: image.best_known_size(),
        needs_engine: image.needs_engine_download,
        engine_selector: image.needs_engine_download.then(|| image.id.clone()),
        image: Some(image.clone()),
        video: None,
        audio: None,
        needs_merge: false,
        container,
        convert_to,
        kept_range: None,
    })
}

fn build_audio(
    allowed: &[&MediaFormat],
    quality: QualityPreference,
    audio_format_id: Option<&str>,
    requested_container: Option<&str>,
) -> AppResult<DownloadPlan> {
    let audio_only: Vec<&MediaFormat> = allowed
        .iter()
        .filter(|format| format.kind == FormatKind::Audio)
        .copied()
        .collect();

    // Falling back to a muxed stream means downloading video bytes we throw
    // away, so it is only done when the source has no audio-only rendition.
    let (chosen, from_muxed) = if let Some(id) = audio_format_id {
        let format = allowed
            .iter()
            .find(|format| format.id == id)
            .copied()
            .ok_or_else(|| AppError::Unsupported("the chosen audio stream is unavailable".into()))?;
        (format, format.has_video)
    } else if !audio_only.is_empty() {
        (pick_audio(&audio_only, quality), false)
    } else {
        let muxed = allowed
            .iter()
            .filter(|format| format.has_audio)
            .max_by(|a, b| compare_by_bitrate(a, b))
            .copied()
            .ok_or_else(|| AppError::Unsupported("no audio stream was offered".into()))?;
        (muxed, true)
    };

    let source_container = chosen.container.clone();
    // Extracting audio out of a video container always needs a rewrite.
    let container = requested_container
        .map(str::to_string)
        .unwrap_or_else(|| if from_muxed { "m4a".to_string() } else { source_container.clone() });
    let convert_to = (from_muxed || container != source_container).then(|| container.clone());

    // The sound taken out of a picture-and-sound rendition is not that
    // rendition: its own label is the picture's ("720p"), and an audio file
    // called "720p - M4A" -- in the list, in History, in a `{quality}` file
    // name -- describes something it is not. Its bitrate says what it is.
    let quality_label = if from_muxed {
        sound_label(chosen)
    } else {
        chosen.quality_label.clone()
    };

    Ok(DownloadPlan {
        label: format!("{} - {}", quality_label, container.to_uppercase()),
        quality_label,
        estimated_bytes: chosen.best_known_size(),
        needs_engine: chosen.needs_engine_download,
        engine_selector: chosen.needs_engine_download.then(|| chosen.id.clone()),
        audio: Some(chosen.clone()),
        video: None,
        image: None,
        needs_merge: false,
        container,
        convert_to,
        kept_range: None,
    })
}

/// What the sound of a rendition is called once it is all that is kept: its
/// bitrate where the source gave one, and plainly "Audio" where it did not.
fn sound_label(format: &MediaFormat) -> String {
    match format.abr {
        Some(kbps) if kbps.is_finite() && kbps >= 1.0 => format!("{} kbps", kbps.round() as u32),
        _ => "Audio".to_string(),
    }
}

fn build_video(
    allowed: &[&MediaFormat],
    quality: QualityPreference,
    video_format_id: Option<&str>,
    audio_format_id: Option<&str>,
    requested_container: Option<&str>,
) -> AppResult<DownloadPlan> {
    // An explicit pair from the advanced selector overrides every rule below.
    if video_format_id.is_some() || audio_format_id.is_some() {
        return build_explicit(allowed, video_format_id, audio_format_id, requested_container);
    }

    let muxed: Vec<&MediaFormat> = allowed
        .iter()
        .filter(|format| format.kind == FormatKind::Muxed)
        .copied()
        .collect();
    let video_only: Vec<&MediaFormat> = allowed
        .iter()
        .filter(|format| format.kind == FormatKind::Video)
        .copied()
        .collect();
    let audio_only: Vec<&MediaFormat> = allowed
        .iter()
        .filter(|format| format.kind == FormatKind::Audio)
        .copied()
        .collect();

    let ceiling = match quality {
        QualityPreference::MaxHeight { height } => Some(height),
        _ => None,
    };

    let best_muxed = pick_video(&muxed, ceiling);
    let best_split = pick_video(&video_only, ceiling);

    // A picture published without sound takes it from a stream of sound alone
    // when the source has one. TikTok has none: its sharpest picture comes
    // without sound, and its only sound sits inside a lower rendition with a
    // picture of its own. That rendition can lend its sound, at the price of
    // downloading its picture only to throw it away -- so it is only ever the
    // fallback, and only from a rendition that names its sound.
    let donor = if audio_only.is_empty() { sound_donor(&muxed) } else { None };

    let chosen_split = match quality {
        // "Auto" avoids a merge when a single-stream rendition is close enough,
        // because merging needs FFmpeg and doubles the work.
        QualityPreference::Auto => match (best_muxed, best_split) {
            // Borrowed sound costs a second whole rendition, which is only
            // worth it when that rendition is far behind the picture: a quarter
            // of the pixels or less. TikTok's 720p beside its 1080p is not --
            // the sound would cost as much as the picture again, for a file
            // that plays everywhere as it is.
            (Some(m), Some(s)) if donor.is_some() && m.pixels() * 4 > s.pixels() => None,
            (Some(m), Some(s)) if m.pixels() * 2 >= s.pixels() => None,
            (Some(_), Some(s)) => Some(s),
            (None, Some(s)) => Some(s),
            _ => None,
        },
        // "Best" takes the highest resolution available, merging if that is
        // what it takes. Whether its sound then comes apart, out of another
        // rendition or not at all does not change the picture: a silent
        // post's sharpest picture is still its best.
        _ => match (best_muxed, best_split) {
            (Some(m), Some(s)) if s.pixels() > m.pixels() => Some(s),
            (None, Some(s)) => Some(s),
            _ => None,
        },
    };

    if let Some(video) = chosen_split {
        let audio = pick_audio_opt(&audio_only, QualityPreference::Best).or(donor);
        return Ok(assemble(video, audio, requested_container));
    }

    if let Some(video) = best_muxed {
        return Ok(assemble(video, None, requested_container));
    }

    // No video at all: fall back to whatever the source does offer rather than
    // failing outright, so an audio-only post still downloads.
    if let Some(video) = pick_video(&video_only, None) {
        let audio = pick_audio_opt(&audio_only, QualityPreference::Best);
        return Ok(assemble(video, audio, requested_container));
    }
    if !audio_only.is_empty() {
        return build_audio(allowed, quality, None, requested_container);
    }
    if allowed.iter().any(|format| format.kind == FormatKind::Image) {
        return build_image(allowed, requested_container);
    }

    Err(AppError::Unsupported(
        "no video stream matched the selected quality".into(),
    ))
}

fn build_explicit(
    allowed: &[&MediaFormat],
    video_format_id: Option<&str>,
    audio_format_id: Option<&str>,
    requested_container: Option<&str>,
) -> AppResult<DownloadPlan> {
    let find = |id: &str| {
        allowed
            .iter()
            .find(|format| format.id == id)
            .copied()
            .ok_or_else(|| AppError::Unsupported("the chosen stream is unavailable".into()))
    };

    let video = video_format_id.map(find).transpose()?;
    let audio = audio_format_id.map(find).transpose()?;

    match (video, audio) {
        (Some(video), audio) => {
            // A muxed video stream plus a separate audio track would give two
            // audio tracks in the output; drop the redundant one.
            let audio = audio.filter(|_| !video.has_audio);
            Ok(assemble(video, audio, requested_container))
        }
        (None, Some(audio)) => {
            let container = requested_container.unwrap_or(&audio.container).to_string();
            let convert_to = (container != audio.container).then(|| container.clone());
            Ok(DownloadPlan {
                quality_label: audio.quality_label.clone(),
                label: format!("{} - {}", audio.quality_label, container.to_uppercase()),
                estimated_bytes: audio.best_known_size(),
                needs_engine: audio.needs_engine_download,
                engine_selector: audio.needs_engine_download.then(|| audio.id.clone()),
                audio: Some(audio.clone()),
                video: None,
                image: None,
                needs_merge: false,
                container,
                convert_to,
                kept_range: None,
            })
        }
        (None, None) => Err(AppError::Unsupported("no stream was selected".into())),
    }
}

fn assemble(
    video: &MediaFormat,
    audio: Option<&MediaFormat>,
    requested_container: Option<&str>,
) -> DownloadPlan {
    // GIF has no sound track, so requesting a video as GIF drops any separate
    // audio stream instead of downloading and merging sound only to throw it away.
    let audio = audio.filter(|_| requested_container != Some("gif"));
    let needs_merge = audio.is_some();
    let source_container = default_container(Some(video), audio);
    let container = requested_container.unwrap_or(&source_container).to_string();

    // A merge already rewrites the container, so a separate conversion pass is
    // only needed when no merge is happening.
    let convert_to = (!needs_merge && container != video.container).then(|| container.clone());

    let needs_engine =
        video.needs_engine_download || audio.is_some_and(|format| format.needs_engine_download);

    let engine_selector = needs_engine.then(|| match audio {
        Some(audio) => format!("{}+{}", video.id, audio.id),
        None => video.id.clone(),
    });

    let estimated_bytes = match (video.best_known_size(), audio.and_then(|a| a.best_known_size())) {
        (Some(v), Some(a)) => Some(v + a),
        // A second whole rendition of unstated size is not a rounding error to
        // leave out of the figure: half of it would be missing. Left unknown,
        // the preview works it out from the rates or says nothing.
        (Some(_), None) if audio.is_some_and(|a| a.has_video) => None,
        (Some(v), None) => Some(v),
        (None, _) => None,
    };

    DownloadPlan {
        quality_label: video.quality_label.clone(),
        label: format!("{} - {}", video.quality_label, container.to_uppercase()),
        estimated_bytes,
        video: Some(video.clone()),
        audio: audio.cloned(),
        image: None,
        needs_merge,
        needs_engine,
        engine_selector,
        container,
        convert_to,
        kept_range: None,
    }
}

/// How widely a video codec plays back without extra components installed.
/// Higher is safer. This only ever breaks a tie *at the same resolution* --
/// resolution is compared first, so asking for the best quality still reaches
/// 4K on sources that only publish it as VP9 or AV1.
fn playback_compatibility(format: &MediaFormat) -> u8 {
    let codec = format.vcodec.as_deref().unwrap_or("").to_ascii_lowercase();
    if codec.starts_with("avc") || codec.starts_with("h264") {
        3
    } else if codec.starts_with("vp9") || codec.starts_with("vp09") || codec.starts_with("vp8") {
        2
    } else if codec.starts_with("av01") || codec.starts_with("av1") {
        1
    } else {
        0
    }
}

fn pick_video<'a>(formats: &[&'a MediaFormat], ceiling: Option<u32>) -> Option<&'a MediaFormat> {
    let within: Vec<&&MediaFormat> = formats
        .iter()
        .filter(|format| match (ceiling, format.height) {
            (Some(limit), Some(height)) => height <= limit,
            (Some(_), None) => false,
            (None, _) => true,
        })
        .collect();

    // Nothing at or below the ceiling: take the smallest available instead of
    // silently jumping to something larger than the user asked for.
    if within.is_empty() {
        return formats
            .iter()
            .min_by_key(|format| format.pixels())
            .copied();
    }

    within
        .into_iter()
        .max_by(|a, b| {
            a.pixels()
                .cmp(&b.pixels())
                // Comparing bitrate across codecs is meaningless -- AV1 at half
                // the bitrate looks the same -- so compatibility is settled
                // first, and bitrate only separates two streams of the same
                // codec and resolution.
                .then_with(|| playback_compatibility(a).cmp(&playback_compatibility(b)))
                .then_with(|| compare_by_bitrate(a, b))
        })
        .copied()
}

fn pick_audio<'a>(formats: &[&'a MediaFormat], quality: QualityPreference) -> &'a MediaFormat {
    if let QualityPreference::AudioBitrate { kbps } = quality {
        let target = f64::from(kbps);
        if let Some(best) = formats
            .iter()
            .filter(|format| format.abr.is_some_and(|abr| abr <= target * 1.05))
            .max_by(|a, b| compare_by_bitrate(a, b))
        {
            return best;
        }
        // Nothing at or under the requested bitrate: the closest one above it
        // is a better answer than nothing.
        if let Some(closest) = formats.iter().min_by(|a, b| {
            let da = (a.abr.unwrap_or(0.0) - target).abs();
            let db = (b.abr.unwrap_or(0.0) - target).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        }) {
            return closest;
        }
    }

    formats
        .iter()
        .max_by(|a, b| compare_by_bitrate(a, b))
        .copied()
        .unwrap_or(formats[0])
}

fn pick_audio_opt<'a>(
    formats: &[&'a MediaFormat],
    quality: QualityPreference,
) -> Option<&'a MediaFormat> {
    (!formats.is_empty()).then(|| pick_audio(formats, quality))
}

/// The rendition whose sound goes with a picture that has none, for a source
/// that keeps no sound apart.
///
/// Only one that names its sound codec. A rendition the engine could not
/// describe is taken to carry sound, which is the right reading for playing
/// it whole; here its sound is asked for by itself, and asking FFmpeg for a
/// track that is not there fails the entire download rather than leaving it
/// quiet.
///
/// Of those: a clean one before a stamped one, then the best sound the source
/// states, then the smallest, since everything else in it is thrown away. The
/// stamp is on the picture, which is discarded, and measured on TikTok
/// (2026-10-08) the stamped rendition's sound ran exactly as long as the clean
/// picture -- but stamped saves have carried an outro before, and the clean
/// rendition is never the worse choice. Of two equal copies -- TikTok lists
/// each rendition once per CDN -- the last listed, which is the copy
/// `pick_video` and Audio mode take as well, so the advanced menu names the
/// same one in both modes.
fn sound_donor<'a>(muxed: &[&'a MediaFormat]) -> Option<&'a MediaFormat> {
    let stamped = |format: &MediaFormat| format.watermarked == Some(true);
    muxed
        .iter()
        .filter(|format| format.has_audio && format.acodec.is_some())
        // Greater is better, so that ties go to the last listed.
        .max_by(|a, b| {
            // An unstated size is the worst case, not the best.
            let size = |format: &MediaFormat| format.best_known_size().unwrap_or(u64::MAX);
            stamped(b)
                .cmp(&stamped(a))
                .then_with(|| {
                    a.abr
                        .unwrap_or(0.0)
                        .partial_cmp(&b.abr.unwrap_or(0.0))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| size(b).cmp(&size(a)))
        })
        .copied()
}

/// Highest useful bitrate a format reports, in kbps.
fn bitrate_of(format: &MediaFormat) -> f64 {
    format.abr.or(format.tbr).or(format.vbr).unwrap_or(0.0)
}

fn compare_by_bitrate(a: &MediaFormat, b: &MediaFormat) -> std::cmp::Ordering {
    bitrate_of(a)
        .partial_cmp(&bitrate_of(b))
        .unwrap_or(std::cmp::Ordering::Equal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MediaKind, PlatformId};

    fn format(
        id: &str,
        kind: FormatKind,
        height: Option<u32>,
        abr: Option<f64>,
        container: &str,
    ) -> MediaFormat {
        MediaFormat {
            id: id.to_string(),
            kind,
            container: container.to_string(),
            protocol: "https".to_string(),
            has_video: matches!(kind, FormatKind::Video | FormatKind::Muxed),
            has_audio: matches!(kind, FormatKind::Audio | FormatKind::Muxed),
            width: height.map(|h| h * 16 / 9),
            height,
            fps: Some(30.0),
            vcodec: matches!(kind, FormatKind::Video | FormatKind::Muxed)
                .then(|| "avc1.640028".to_string()),
            acodec: matches!(kind, FormatKind::Audio | FormatKind::Muxed)
                .then(|| "mp4a.40.2".to_string()),
            tbr: Some(1000.0),
            vbr: None,
            abr,
            filesize: Some(1_000_000),
            filesize_approx: None,
            quality_label: height
                .map(|h| format!("{h}p"))
                .or_else(|| abr.map(|a| format!("{a} kbps")))
                .unwrap_or_else(|| "Original".to_string()),
            watermarked: None,
            note: None,
            needs_engine_download: false,
            language: None,
            language_preference: None,
            url: Some(format!("https://cdn.test/{id}")),
            http_headers: Vec::new(),
        }
    }

    fn metadata(formats: Vec<MediaFormat>) -> MediaMetadata {
        MediaMetadata {
            url: "https://example.test/x".into(),
            canonical_url: "https://example.test/x".into(),
            platform: PlatformId::Youtube,
            platform_label: "YouTube".into(),
            provider_id: "engine".into(),
            media_kind: MediaKind::Video,
            title: "t".into(),
            creator: None,
            description: None,
            thumbnail_url: None,
            duration_sec: None,
            view_count: None,
            like_count: None,
            upload_date: None,
            is_live: false,
            formats,
            entry_count: None,
            watermark_support: WatermarkSupport::NotApplicable,
            range_fetchable: false,
            warnings: Vec::new(),
            entries: Vec::new(),
            tracks: Vec::new(),
            items: Vec::new(),
            music: None,
            listing: false,
            list_url: None,
            subtitles: Vec::new(),
            file_tags: Default::default(),
        }
    }

    fn plan(meta: &MediaMetadata, quality: QualityPreference) -> DownloadPlan {
        build(
            meta,
            DownloadMode::Video,
            quality,
            None,
            None,
            None,
            WatermarkPreference::Any,
        )
        .unwrap()
    }

    #[test]
    fn best_merges_when_the_split_stream_is_higher_resolution() {
        let meta = metadata(vec![
            format("18", FormatKind::Muxed, Some(360), Some(96.0), "mp4"),
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = plan(&meta, QualityPreference::Best);
        assert!(result.needs_merge);
        assert_eq!(result.video.as_ref().unwrap().id, "137");
        assert_eq!(result.audio.as_ref().unwrap().id, "140");
        assert_eq!(result.container, "mp4");
        assert_eq!(result.quality_label, "1080p");
    }

    #[test]
    fn auto_prefers_a_single_stream_when_it_is_close_enough() {
        let meta = metadata(vec![
            format("22", FormatKind::Muxed, Some(1080), Some(96.0), "mp4"),
            format("400", FormatKind::Video, Some(1440), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = plan(&meta, QualityPreference::Auto);
        assert!(!result.needs_merge);
        assert_eq!(result.video.as_ref().unwrap().id, "22");
    }

    #[test]
    fn auto_merges_when_the_single_stream_is_a_full_step_behind() {
        // The common case: a site caps its muxed rendition at 720p while
        // offering 1080p as separate streams. Auto should take the 1080p.
        let meta = metadata(vec![
            format("22", FormatKind::Muxed, Some(720), Some(96.0), "mp4"),
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = plan(&meta, QualityPreference::Auto);
        assert!(result.needs_merge);
        assert_eq!(result.video.as_ref().unwrap().id, "137");
    }

    #[test]
    fn auto_still_merges_when_the_single_stream_is_far_worse() {
        let meta = metadata(vec![
            format("18", FormatKind::Muxed, Some(240), Some(64.0), "mp4"),
            format("313", FormatKind::Video, Some(2160), None, "webm"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = plan(&meta, QualityPreference::Auto);
        assert!(result.needs_merge);
        assert_eq!(result.video.as_ref().unwrap().id, "313");
    }

    #[test]
    fn at_equal_resolution_the_more_compatible_codec_wins() {
        let mut av1 = format("av1-480", FormatKind::Video, Some(480), None, "mp4");
        av1.vcodec = Some("av01.0.05M.08".into());
        av1.tbr = Some(400.0);
        let mut h264 = format("h264-480", FormatKind::Video, Some(480), None, "mp4");
        h264.vcodec = Some("avc1.4d401e".into());
        h264.tbr = Some(300.0);

        let meta = metadata(vec![av1, h264, format("140", FormatKind::Audio, None, Some(128.0), "m4a")]);
        let result = plan(&meta, QualityPreference::MaxHeight { height: 480 });
        assert_eq!(
            result.video.as_ref().unwrap().id,
            "h264-480",
            "H.264 should win a tie against AV1 at the same resolution"
        );
    }

    #[test]
    fn compatibility_never_costs_resolution() {
        let mut av1_4k = format("av1-2160", FormatKind::Video, Some(2160), None, "webm");
        av1_4k.vcodec = Some("av01.0.12M.08".into());
        let mut h264_1080 = format("h264-1080", FormatKind::Video, Some(1080), None, "mp4");
        h264_1080.vcodec = Some("avc1.640028".into());

        let meta = metadata(vec![
            av1_4k,
            h264_1080,
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = plan(&meta, QualityPreference::Best);
        assert_eq!(
            result.video.as_ref().unwrap().id,
            "av1-2160",
            "best quality must still reach 4K even when only AV1 offers it"
        );
    }

    #[test]
    fn a_height_ceiling_is_respected() {
        let meta = metadata(vec![
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("136", FormatKind::Video, Some(720), None, "mp4"),
            format("135", FormatKind::Video, Some(480), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = plan(&meta, QualityPreference::MaxHeight { height: 720 });
        assert_eq!(result.video.as_ref().unwrap().height, Some(720));
    }

    #[test]
    fn a_ceiling_below_everything_falls_back_to_the_smallest() {
        let meta = metadata(vec![
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("136", FormatKind::Video, Some(720), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = plan(&meta, QualityPreference::MaxHeight { height: 144 });
        assert_eq!(result.video.as_ref().unwrap().height, Some(720));
    }

    #[test]
    fn vp9_with_opus_lands_in_webm_and_h264_with_aac_in_mp4() {
        let mut vp9 = format("313", FormatKind::Video, Some(2160), None, "webm");
        vp9.vcodec = Some("vp9".into());
        let mut opus = format("251", FormatKind::Audio, None, Some(160.0), "webm");
        opus.acodec = Some("opus".into());
        let meta = metadata(vec![vp9, opus]);
        assert_eq!(plan(&meta, QualityPreference::Best).container, "webm");

        let meta = metadata(vec![
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        assert_eq!(plan(&meta, QualityPreference::Best).container, "mp4");
    }

    #[test]
    fn a_codec_pair_no_container_holds_falls_back_to_matroska() {
        // WebM cannot hold AAC and MP4 cannot hold VP9, so neither stream would
        // survive a copy into the other's container. This is the pairing that
        // made FFmpeg refuse the merge with "Only VP8 or VP9 or AV1 video and
        // Vorbis or Opus audio ... are supported for WebM".
        let mut vp9 = format("313", FormatKind::Video, Some(2160), None, "webm");
        vp9.vcodec = Some("vp9".into());
        let meta = metadata(vec![vp9, format("140", FormatKind::Audio, None, Some(128.0), "m4a")]);
        assert_eq!(plan(&meta, QualityPreference::Best).container, "mkv");

        let mut h264 = format("137", FormatKind::Video, Some(1080), None, "mp4");
        h264.vcodec = Some("avc1.640028".into());
        let mut opus = format("251", FormatKind::Audio, None, Some(160.0), "webm");
        opus.acodec = Some("opus".into());
        let meta = metadata(vec![h264, opus]);
        assert_eq!(plan(&meta, QualityPreference::Best).container, "mkv");
    }

    #[test]
    fn av1_pairs_with_either_container_depending_on_the_audio() {
        let mut av1 = format("399", FormatKind::Video, Some(1080), None, "mp4");
        av1.vcodec = Some("av01.0.08M.08".into());

        let mut opus = format("251", FormatKind::Audio, None, Some(160.0), "webm");
        opus.acodec = Some("opus".into());
        let meta = metadata(vec![av1.clone(), opus]);
        assert_eq!(plan(&meta, QualityPreference::Best).container, "webm");

        let meta = metadata(vec![av1, format("140", FormatKind::Audio, None, Some(128.0), "m4a")]);
        assert_eq!(plan(&meta, QualityPreference::Best).container, "mp4");
    }

    #[test]
    fn a_single_stream_keeps_the_container_it_arrived_in() {
        // No merge means no remux, so the source's own container is the answer
        // and `convert_to` stays empty.
        let mut muxed = format("18", FormatKind::Muxed, Some(360), Some(96.0), "webm");
        muxed.vcodec = Some("vp9".into());
        muxed.acodec = Some("opus".into());
        let result = plan(&metadata(vec![muxed]), QualityPreference::Best);
        assert_eq!(result.container, "webm");
        assert!(result.convert_to.is_none());
        assert!(!result.needs_merge);
    }

    #[test]
    fn audio_mode_prefers_an_audio_only_stream() {
        let meta = metadata(vec![
            format("18", FormatKind::Muxed, Some(360), Some(96.0), "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = build(
            &meta,
            DownloadMode::Audio,
            QualityPreference::Best,
            None,
            None,
            None,
            WatermarkPreference::Any,
        )
        .unwrap();
        assert_eq!(result.audio.as_ref().unwrap().id, "140");
        assert!(result.video.is_none());
        assert!(result.convert_to.is_none());
    }

    #[test]
    fn audio_mode_extracts_from_video_when_that_is_all_there_is() {
        let meta = metadata(vec![format("18", FormatKind::Muxed, Some(360), Some(96.0), "mp4")]);
        let result = build(
            &meta,
            DownloadMode::Audio,
            QualityPreference::Best,
            None,
            None,
            None,
            WatermarkPreference::Any,
        )
        .unwrap();
        assert_eq!(result.convert_to.as_deref(), Some("m4a"));
    }

    #[test]
    fn a_requested_audio_bitrate_picks_the_closest_at_or_below_it() {
        let meta = metadata(vec![
            format("a", FormatKind::Audio, None, Some(320.0), "m4a"),
            format("b", FormatKind::Audio, None, Some(192.0), "m4a"),
            format("c", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = build(
            &meta,
            DownloadMode::Audio,
            QualityPreference::AudioBitrate { kbps: 192 },
            None,
            None,
            None,
            WatermarkPreference::Any,
        )
        .unwrap();
        assert_eq!(result.audio.as_ref().unwrap().id, "b");
    }

    #[test]
    fn a_requested_container_triggers_conversion() {
        let meta = metadata(vec![format("140", FormatKind::Audio, None, Some(128.0), "m4a")]);
        let result = build(
            &meta,
            DownloadMode::Audio,
            QualityPreference::Best,
            None,
            None,
            Some("mp3"),
            WatermarkPreference::Any,
        )
        .unwrap();
        assert_eq!(result.container, "mp3");
        assert_eq!(result.convert_to.as_deref(), Some("mp3"));
    }

    #[test]
    fn watermark_only_sources_are_refused_when_clean_is_required() {
        let mut meta = metadata(vec![format("d", FormatKind::Muxed, Some(720), Some(128.0), "mp4")]);
        meta.watermark_support = WatermarkSupport::WatermarkedOnly;
        let err = build(
            &meta,
            DownloadMode::Video,
            QualityPreference::Best,
            None,
            None,
            None,
            WatermarkPreference::CleanOnly,
        )
        .unwrap_err();
        assert_eq!(err.code(), "unsupported");
    }

    #[test]
    fn clean_only_skips_the_stamped_rendition() {
        let mut stamped = format("download_addr", FormatKind::Muxed, Some(1080), Some(128.0), "mp4");
        stamped.watermarked = Some(true);
        let mut clean = format("play_addr", FormatKind::Muxed, Some(720), Some(128.0), "mp4");
        clean.watermarked = Some(false);

        let mut meta = metadata(vec![stamped, clean]);
        meta.watermark_support = WatermarkSupport::CleanAvailable;

        let result = build(
            &meta,
            DownloadMode::Video,
            QualityPreference::Best,
            None,
            None,
            None,
            WatermarkPreference::CleanOnly,
        )
        .unwrap();
        assert_eq!(result.video.as_ref().unwrap().id, "play_addr");
    }

    #[test]
    fn an_explicit_pair_is_used_verbatim() {
        let meta = metadata(vec![
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("136", FormatKind::Video, Some(720), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = build(
            &meta,
            DownloadMode::Video,
            QualityPreference::Best,
            Some("136"),
            Some("140"),
            None,
            WatermarkPreference::Any,
        )
        .unwrap();
        assert_eq!(result.video.as_ref().unwrap().id, "136");
        assert!(result.needs_merge);
    }

    #[test]
    fn a_muxed_choice_does_not_pick_up_a_second_audio_track() {
        let meta = metadata(vec![
            format("18", FormatKind::Muxed, Some(360), Some(96.0), "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = build(
            &meta,
            DownloadMode::Video,
            QualityPreference::Best,
            Some("18"),
            Some("140"),
            None,
            WatermarkPreference::Any,
        )
        .unwrap();
        assert!(!result.needs_merge);
        assert!(result.audio.is_none());
    }

    #[test]
    fn an_unknown_format_id_is_an_error() {
        let meta = metadata(vec![format("137", FormatKind::Video, Some(1080), None, "mp4")]);
        assert!(build(
            &meta,
            DownloadMode::Video,
            QualityPreference::Best,
            Some("nope"),
            None,
            None,
            WatermarkPreference::Any,
        )
        .is_err());
    }

    #[test]
    fn a_segmented_stream_is_routed_to_the_engine() {
        let mut video = format("hls-1080", FormatKind::Muxed, Some(1080), Some(128.0), "mp4");
        video.needs_engine_download = true;
        video.protocol = "m3u8_native".into();
        let meta = metadata(vec![video]);
        let result = plan(&meta, QualityPreference::Best);
        assert!(result.needs_engine);
        assert_eq!(result.engine_selector.as_deref(), Some("hls-1080"));
    }

    #[test]
    fn an_engine_download_counts_as_one_step() {
        let mut video = format("hls-1080", FormatKind::Muxed, Some(1080), Some(128.0), "mp4");
        video.needs_engine_download = true;
        video.protocol = "m3u8_native".into();
        let meta = metadata(vec![video]);
        // The engine fetches and merges opaquely, so there is one step to show.
        assert_eq!(plan(&meta, QualityPreference::Best).stage_count(), 1);
    }

    #[test]
    fn stage_count_covers_every_step() {
        let meta = metadata(vec![
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        // Two downloads plus a merge.
        assert_eq!(plan(&meta, QualityPreference::Best).stage_count(), 3);

        let meta = metadata(vec![format("18", FormatKind::Muxed, Some(360), Some(96.0), "mp4")]);
        assert_eq!(plan(&meta, QualityPreference::Best).stage_count(), 1);
    }

    #[test]
    fn video_mode_degrades_to_audio_when_no_video_exists() {
        let meta = metadata(vec![format("140", FormatKind::Audio, None, Some(128.0), "m4a")]);
        let result = plan(&meta, QualityPreference::Best);
        assert!(result.video.is_none());
        assert_eq!(result.audio.as_ref().unwrap().id, "140");
    }

    fn image(id: &str, width: u32, height: u32, container: &str) -> MediaFormat {
        let mut picture = format(id, FormatKind::Image, None, None, container);
        picture.width = Some(width);
        picture.height = Some(height);
        picture.quality_label = format!("{width}x{height}");
        picture
    }

    fn build_with(
        meta: &MediaMetadata,
        mode: DownloadMode,
        container: Option<&str>,
    ) -> DownloadPlan {
        build(
            meta,
            mode,
            QualityPreference::Best,
            None,
            None,
            container,
            WatermarkPreference::Any,
        )
        .unwrap()
    }

    #[test]
    fn image_mode_takes_the_largest_picture() {
        let meta = metadata(vec![image("small", 320, 400, "jpg"), image("full", 1440, 1800, "jpg")]);
        let result = build_with(&meta, DownloadMode::Image, None);
        assert_eq!(result.image.as_ref().unwrap().id, "full");
        assert_eq!(result.container, "jpg");
        assert!(result.convert_to.is_none());
    }

    #[test]
    fn a_video_among_photos_is_still_downloaded_as_a_video() {
        // Every item of a gallery is queued with the options chosen for the
        // first, which here was a photo.
        let meta = metadata(vec![
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = build_with(&meta, DownloadMode::Image, Some("png"));
        assert_eq!(result.video.as_ref().unwrap().id, "137");
        assert_eq!(result.container, "mp4", "a picture format must not reach a video");
        assert!(result.image.is_none());
    }

    #[test]
    fn a_photo_is_downloaded_as_a_photo_whatever_mode_was_chosen() {
        let meta = metadata(vec![image("full", 1080, 1350, "jpg")]);
        for mode in [DownloadMode::Video, DownloadMode::Audio] {
            let result = build_with(&meta, mode, Some("mp3"));
            assert_eq!(result.image.as_ref().unwrap().id, "full");
            assert_eq!(result.container, "jpg");
            assert!(result.convert_to.is_none());
        }
    }

    #[test]
    fn audio_mode_on_a_photo_post_with_a_soundtrack_takes_the_sound() {
        let meta = metadata(vec![
            image("full", 1080, 1350, "jpg"),
            format("audio", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = build_with(&meta, DownloadMode::Audio, None);
        assert_eq!(result.audio.as_ref().unwrap().id, "audio");

        let result = build_with(&meta, DownloadMode::Video, None);
        assert_eq!(result.image.as_ref().unwrap().id, "full");
    }

    #[test]
    fn a_requested_picture_format_converts_the_image() {
        let meta = metadata(vec![image("full", 1080, 1350, "jpg")]);
        let result = build_with(&meta, DownloadMode::Image, Some("png"));
        assert_eq!(result.container, "png");
        assert_eq!(result.convert_to.as_deref(), Some("png"));
    }

    fn with_protocol(id: &str, kind: FormatKind, protocol: &str) -> MediaFormat {
        let mut chosen = format(id, kind, Some(1080), Some(128.0), "mp4");
        chosen.protocol = protocol.into();
        chosen
    }

    #[test]
    fn a_progressive_file_is_the_best_case_for_a_range_not_a_refusal() {
        let meta = metadata(vec![with_protocol("18", FormatKind::Muxed, "https")]);
        assert!(plan(&meta, QualityPreference::Best).supports_range());
    }

    #[test]
    fn an_hls_rendition_can_still_be_cut_into() {
        // Only the segments covering the marks come down, and the cut lands on
        // a segment edge unless the keyframes are forced. Coarse is not the
        // same as impossible.
        let meta = metadata(vec![with_protocol("hls-1080", FormatKind::Muxed, "m3u8_native")]);
        assert!(plan(&meta, QualityPreference::Best).supports_range());
    }

    #[test]
    fn a_stream_handed_out_in_numbered_pieces_cannot_be() {
        let meta = metadata(vec![with_protocol(
            "dash-1080",
            FormatKind::Muxed,
            "http_dash_segments",
        )]);
        assert!(!plan(&meta, QualityPreference::Best).supports_range());
    }

    #[test]
    fn one_unseekable_half_of_a_pair_sinks_the_whole_range() {
        // The two streams are cut in one pass over both, so this is not a
        // question that can be answered for each of them separately.
        let mut audio = with_protocol("140", FormatKind::Audio, "http_dash_segments");
        audio.height = None;
        let meta = metadata(vec![with_protocol("137", FormatKind::Video, "https"), audio]);
        let result = plan(&meta, QualityPreference::Best);
        assert!(result.needs_merge);
        assert!(!result.supports_range());
    }

    #[test]
    fn a_picture_has_no_length_to_take_a_piece_of() {
        let meta = metadata(vec![image("full", 1080, 1350, "jpg")]);
        let result = build_with(&meta, DownloadMode::Image, None);
        assert!(!result.supports_range());
    }

    #[test]
    fn the_estimate_is_of_the_piece_that_is_kept_not_of_the_whole_stream() {
        let meta = metadata(vec![format("18", FormatKind::Muxed, Some(1080), Some(128.0), "mp4")]);
        let mut result = plan(&meta, QualityPreference::Best);
        assert_eq!(result.estimated_bytes, Some(1_000_000));

        result.keep_range(
            KeptRange {
                start_sec: 30.0,
                end_sec: 40.0,
            },
            Some(100.0),
        );
        assert_eq!(result.estimated_bytes, Some(100_000));
        assert_eq!(
            result.kept_range,
            Some(KeptRange {
                start_sec: 30.0,
                end_sec: 40.0
            })
        );
    }

    #[test]
    fn a_range_as_long_as_the_video_costs_what_the_video_costs() {
        let meta = metadata(vec![format("18", FormatKind::Muxed, Some(1080), Some(128.0), "mp4")]);
        let mut result = plan(&meta, QualityPreference::Best);
        result.keep_range(
            KeptRange {
                start_sec: 0.0,
                end_sec: 200.0,
            },
            Some(100.0),
        );
        assert_eq!(result.estimated_bytes, Some(1_000_000));
    }

    #[test]
    fn an_unknown_duration_leaves_the_estimate_where_it_was() {
        // There is nothing to take a fraction of, and a figure invented here
        // would be a smaller number with no more truth in it.
        let meta = metadata(vec![format("18", FormatKind::Muxed, Some(1080), Some(128.0), "mp4")]);
        for duration in [None, Some(0.0), Some(f64::NAN)] {
            let mut result = plan(&meta, QualityPreference::Best);
            result.keep_range(
                KeptRange {
                    start_sec: 30.0,
                    end_sec: 40.0,
                },
                duration,
            );
            assert_eq!(result.estimated_bytes, Some(1_000_000));
            assert!(result.kept_range.is_some());
        }
    }

    fn dub(id: &str, language: &str, preference: i64, abr: f64, container: &str) -> MediaFormat {
        let mut track = format(id, FormatKind::Audio, None, Some(abr), container);
        track.language = Some(language.into());
        track.language_preference = Some(preference);
        track
    }

    /// A Japanese series with dubs, as YouTube lists it: the dubs at -1, the
    /// original at 10, and the Hindi dub a hair above the rest in bitrate.
    fn dubbed() -> MediaMetadata {
        metadata(vec![
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            dub("251-0", "en", -1, 125.3, "webm"),
            dub("251-9", "hi", -1, 130.6, "webm"),
            dub("251-10", "ja", 10, 127.5, "webm"),
            dub("140-0", "en", -1, 129.5, "m4a"),
            dub("140-10", "ja", 10, 129.5, "m4a"),
        ])
    }

    fn request(mode: DownloadMode, audio_language: Option<&str>) -> DownloadRequest {
        DownloadRequest {
            url: "https://example.test/x".into(),
            mode,
            quality: QualityPreference::Best,
            video_format_id: None,
            audio_format_id: None,
            container: None,
            watermark: WatermarkPreference::Any,
            output_dir: None,
            title: None,
            thumbnail_url: None,
            platform: None,
            entry: None,
            audio_language: audio_language.map(str::to_string),
            collection: None,
            subtitle_language: None,
            external_subtitle: None,
            embed_subtitles: false,
            subtitles_only: false,
            split_chapters: false,
            connections: None,
            source: None,
        }
    }

    #[test]
    fn a_dubbed_video_keeps_its_original_voice() {
        let meta = dubbed();
        for mode in [DownloadMode::Video, DownloadMode::Audio] {
            let plan = for_request(&meta, &request(mode, None)).unwrap();
            assert_eq!(plan.audio.as_ref().unwrap().language.as_deref(), Some("ja"), "{mode:?}");
        }
    }

    #[test]
    fn a_dub_is_taken_when_it_is_asked_for() {
        let plan = for_request(&dubbed(), &request(DownloadMode::Video, Some("en"))).unwrap();
        assert_eq!(plan.audio.as_ref().unwrap().language.as_deref(), Some("en"));

        // A language the video does not have is no reason to fail.
        let plan = for_request(&dubbed(), &request(DownloadMode::Video, Some("tr"))).unwrap();
        assert_eq!(plan.audio.as_ref().unwrap().language.as_deref(), Some("ja"));
    }

    #[test]
    fn one_language_is_no_choice_at_all() {
        let mut meta = metadata(vec![
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            dub("251", "en", -1, 130.0, "webm"),
            dub("140", "en", -1, 129.5, "m4a"),
        ]);
        let plan = for_request(&meta, &request(DownloadMode::Audio, None)).unwrap();
        assert_eq!(plan.audio.as_ref().unwrap().id, "251");

        // Unnamed languages leave the choice to bitrate, as before.
        meta.formats.iter_mut().for_each(|format| format.language = None);
        assert!(for_request(&meta, &request(DownloadMode::Audio, None)).is_ok());
    }

    #[test]
    fn estimated_size_adds_both_streams() {
        let meta = metadata(vec![
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        assert_eq!(plan(&meta, QualityPreference::Best).estimated_bytes, Some(2_000_000));
    }

    /// A TikTok video as the engine listed it on 2026-10-08
    /// (@edat673243/video/7691247381555268877, yt-dlp 2026.08.19): H.265
    /// pictures with no sound at 576, 720 and 1080, the only clean sound inside
    /// the H.264 720p rendition, and the stamped `download` rendition with no
    /// size or dimensions -- every clean one listed twice, once per CDN.
    /// Nothing is offered as sound alone. Measured with ffprobe: the 1080p file
    /// holds a single HEVC stream, and the 720p one AAC at index 0 and H.264 at
    /// index 1.
    fn tiktok_hevc() -> MediaMetadata {
        let hevc = |id: &str, side: u32, kbps: f64, size: u64| {
            let mut picture = format(id, FormatKind::Video, Some(side), None, "mp4");
            picture.width = Some(side);
            picture.vcodec = Some("h265".into());
            picture.tbr = Some(kbps);
            picture.vbr = Some(kbps);
            picture.abr = Some(0.0);
            picture.filesize = Some(size);
            picture.watermarked = Some(false);
            picture
        };
        let h264 = |id: &str| {
            let mut both = format(id, FormatKind::Muxed, Some(720), None, "mp4");
            both.width = Some(720);
            both.vcodec = Some("h264".into());
            both.acodec = Some("aac".into());
            both.tbr = Some(1207.0);
            both.filesize = Some(37_655_063);
            both.watermarked = Some(false);
            both
        };
        let mut stamped = format("download", FormatKind::Muxed, None, None, "mp4");
        stamped.vcodec = Some("h264".into());
        stamped.acodec = Some("aac".into());
        stamped.tbr = None;
        stamped.filesize = None;
        stamped.watermarked = Some(true);
        stamped.quality_label = "watermarked".into();

        let mut meta = metadata(vec![
            hevc("bytevc1_1080p_1511769-0", 1080, 1511.0, 36_463_968),
            hevc("bytevc1_1080p_1511769-1", 1080, 1511.0, 36_463_968),
            h264("h264_720p_1207492-0"),
            h264("h264_720p_1207492-1"),
            hevc("bytevc1_720p_808614-0", 720, 808.0, 20_393_089),
            hevc("bytevc1_720p_808614-1", 720, 808.0, 20_393_089),
            hevc("bytevc1_540p_499667-0", 576, 499.0, 12_860_076),
            hevc("bytevc1_540p_499667-1", 576, 499.0, 12_860_076),
            stamped,
        ]);
        meta.platform = PlatformId::Tiktok;
        meta.watermark_support = WatermarkSupport::CleanAvailable;
        meta.duration_sec = Some(249.0);
        meta
    }

    #[test]
    fn a_picture_with_no_sound_takes_it_from_a_rendition_that_has_some() {
        // The download that arrived silent: 1080p H.265 and nothing else.
        let meta = tiktok_hevc();
        for quality in [QualityPreference::Best, QualityPreference::MaxHeight { height: 1080 }] {
            let result = plan(&meta, quality);
            // Of two equal copies the last listed, as everywhere in this file.
            assert_eq!(result.video.as_ref().unwrap().id, "bytevc1_1080p_1511769-1", "{quality:?}");
            assert_eq!(
                result.audio.as_ref().map(|audio| audio.id.as_str()),
                Some("h264_720p_1207492-1"),
                "{quality:?}"
            );
            assert!(result.needs_merge);
            assert!(result.sound_from_muxed());
            assert_eq!(result.container, "mp4");
            assert_eq!(result.label, "1080p - MP4");
            // What the button fetches, which is both renditions whole.
            assert_eq!(result.estimated_bytes, Some(36_463_968 + 37_655_063));
            assert_eq!(result.stage_count(), 3);
            assert_eq!(
                result.selector_for_engine(),
                "bytevc1_1080p_1511769-1+h264_720p_1207492-1",
                "the picture first: the engine merge drops the second input's picture by its index"
            );
        }
    }

    #[test]
    fn auto_takes_the_rendition_with_its_own_sound_rather_than_fetching_a_second() {
        let result = plan(&tiktok_hevc(), QualityPreference::Auto);
        assert_eq!(result.video.as_ref().unwrap().id, "h264_720p_1207492-1");
        assert!(result.audio.is_none());
        assert!(!result.needs_merge);
        assert!(!result.sound_from_muxed());
        assert_eq!(result.label, "720p - MP4");
        assert_eq!(result.estimated_bytes, Some(37_655_063));
    }

    #[test]
    fn auto_still_borrows_when_the_rendition_with_sound_is_far_smaller() {
        // The sound costs a 240p rendition, a small fraction of the picture,
        // and the alternative is a 240p film.
        let meta = metadata(vec![
            format("240", FormatKind::Muxed, Some(240), None, "mp4"),
            format("1080", FormatKind::Video, Some(1080), None, "mp4"),
        ]);
        let result = plan(&meta, QualityPreference::Auto);
        assert_eq!(result.video.as_ref().unwrap().id, "1080");
        assert_eq!(result.audio.as_ref().unwrap().id, "240");
        assert!(result.sound_from_muxed());
    }

    #[test]
    fn a_ceiling_the_muxed_rendition_meets_needs_nothing_borrowed() {
        let result = plan(&tiktok_hevc(), QualityPreference::MaxHeight { height: 720 });
        assert_eq!(result.video.as_ref().unwrap().id, "h264_720p_1207492-1");
        assert!(!result.needs_merge);
    }

    #[test]
    fn a_ceiling_below_every_rendition_with_sound_still_gets_sound() {
        // The menu offers 576p because the silent H.265 rendition has it. The
        // picture keeps to the ceiling and the sound comes from the 720p one.
        let result = plan(&tiktok_hevc(), QualityPreference::MaxHeight { height: 576 });
        assert_eq!(result.video.as_ref().unwrap().height, Some(576));
        assert_eq!(result.audio.as_ref().unwrap().id, "h264_720p_1207492-1");
        assert_eq!(result.label, "576p - MP4");
    }

    #[test]
    fn clean_only_still_finds_the_sound() {
        let result = build(
            &tiktok_hevc(),
            DownloadMode::Video,
            QualityPreference::Best,
            None,
            None,
            None,
            WatermarkPreference::CleanOnly,
        )
        .unwrap();
        assert_eq!(result.video.as_ref().unwrap().height, Some(1080));
        assert_eq!(result.audio.as_ref().unwrap().id, "h264_720p_1207492-1");
    }

    #[test]
    fn a_stamped_rendition_lends_its_sound_only_when_nothing_clean_has_any() {
        let mut meta = tiktok_hevc();
        meta.formats.retain(|format| !format.id.starts_with("h264_"));
        let result = plan(&meta, QualityPreference::Best);
        assert_eq!(result.video.as_ref().unwrap().height, Some(1080));
        assert_eq!(result.audio.as_ref().unwrap().id, "download");
        // Its size is not stated, and counting it as nothing would announce
        // half the download.
        assert_eq!(result.estimated_bytes, None);
    }

    #[test]
    fn a_rendition_that_does_not_name_its_sound_is_never_asked_for_it() {
        // Read as carrying sound, the way the engine reads it, but asking
        // FFmpeg for `1:a:0` out of it would fail the download if it has none.
        // Its own sound, if any, comes with its own picture instead.
        let mut unnamed = format("http-720", FormatKind::Muxed, Some(720), None, "mp4");
        unnamed.acodec = None;
        let meta = metadata(vec![format("hls-1080", FormatKind::Video, Some(1080), None, "mp4"), unnamed]);
        for quality in [QualityPreference::Best, QualityPreference::Auto] {
            let result = plan(&meta, quality);
            // Exactly what was chosen before there was any borrowing.
            assert_eq!(result.video.as_ref().unwrap().id, "hls-1080", "{quality:?}");
            assert!(result.audio.is_none());
            assert!(!result.needs_merge);
            assert!(!result.sound_from_muxed());
        }
    }

    #[test]
    fn a_silent_post_keeps_its_sharpest_picture() {
        // Instagram and Facebook with no sound to offer: their DASH pictures
        // state they have none, and the progressive file names no sound codec.
        // Nothing can be borrowed, and nothing about the choice changes.
        let mut progressive = format("8", FormatKind::Muxed, Some(1280), None, "mp4");
        progressive.width = Some(720);
        progressive.acodec = None;
        let mut dash = format("dash-1920v", FormatKind::Video, Some(1920), None, "mp4");
        dash.width = Some(1080);
        let meta = metadata(vec![progressive, dash]);
        for quality in [QualityPreference::Best, QualityPreference::Auto] {
            let result = plan(&meta, quality);
            assert_eq!(result.video.as_ref().unwrap().id, "dash-1920v", "{quality:?}");
            assert!(result.audio.is_none());
        }
    }

    #[test]
    fn audio_mode_and_the_borrowed_sound_name_the_same_copy() {
        // The advanced panel shows one entry per rendition; the copy Video
        // mode borrows from and the copy Audio mode extracts from have to be
        // the same one, or the menu shows a blank for one of them.
        let meta = tiktok_hevc();
        let borrowed = plan(&meta, QualityPreference::Best).audio.unwrap().id;
        let extracted = build_with(&meta, DownloadMode::Audio, None).audio.unwrap().id;
        assert_eq!(borrowed, "h264_720p_1207492-1");
        assert_eq!(extracted, borrowed);
    }

    #[test]
    fn a_picture_with_no_sound_anywhere_is_still_downloaded() {
        let meta = metadata(vec![format("1080", FormatKind::Video, Some(1080), None, "mp4")]);
        let result = plan(&meta, QualityPreference::Best);
        assert_eq!(result.video.as_ref().unwrap().id, "1080");
        assert!(result.audio.is_none());
    }

    #[test]
    fn sound_kept_apart_is_never_borrowed_from_a_rendition() {
        // YouTube, X, Instagram: a stream of sound alone exists, and is taken
        // exactly as before.
        let meta = metadata(vec![
            format("18", FormatKind::Muxed, Some(360), Some(96.0), "mp4"),
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        for quality in [QualityPreference::Best, QualityPreference::Auto] {
            let result = plan(&meta, quality);
            assert_eq!(result.audio.as_ref().unwrap().id, "140", "{quality:?}");
            assert!(!result.sound_from_muxed());
        }
    }

    #[test]
    fn the_sound_alone_comes_out_of_the_rendition_that_has_it() {
        let result = build_with(&tiktok_hevc(), DownloadMode::Audio, None);
        let sound = result.audio.as_ref().unwrap();
        assert!(sound.id.starts_with("h264_720p_"), "{}", sound.id);
        assert!(result.video.is_none());
        assert_eq!(result.container, "m4a");
        assert_eq!(result.convert_to.as_deref(), Some("m4a"));
    }

    #[test]
    fn an_explicit_picture_can_take_its_sound_from_a_rendition_with_both() {
        let result = build(
            &tiktok_hevc(),
            DownloadMode::Video,
            QualityPreference::Best,
            Some("bytevc1_1080p_1511769-0"),
            Some("h264_720p_1207492-0"),
            None,
            WatermarkPreference::Any,
        )
        .unwrap();
        assert!(result.needs_merge);
        assert!(result.sound_from_muxed());
    }

    #[test]
    fn sound_taken_out_of_a_picture_is_named_by_its_bitrate_not_the_picture() {
        let audio = |abr| {
            let meta = metadata(vec![format("m", FormatKind::Muxed, Some(720), abr, "mp4")]);
            build(
                &meta,
                DownloadMode::Audio,
                QualityPreference::Best,
                None,
                None,
                None,
                WatermarkPreference::Any,
            )
            .unwrap()
        };

        let named = audio(Some(127.6));
        assert_eq!(named.quality_label, "128 kbps");
        assert_eq!(named.label, "128 kbps - M4A");

        // A source that gave no bitrate still does not call it "720p".
        assert_eq!(audio(None).quality_label, "Audio");

        // A rendition that is sound alone keeps its own name.
        let meta = metadata(vec![format("a", FormatKind::Audio, None, Some(160.0), "m4a")]);
        let alone = build(
            &meta,
            DownloadMode::Audio,
            QualityPreference::Best,
            None,
            None,
            None,
            WatermarkPreference::Any,
        )
        .unwrap();
        assert_eq!(alone.quality_label, "160 kbps");
    }

    #[test]
    fn requesting_gif_for_a_split_video_drops_separate_audio_and_converts() {
        let meta = metadata(vec![
            format("137", FormatKind::Video, Some(1080), None, "mp4"),
            format("140", FormatKind::Audio, None, Some(128.0), "m4a"),
        ]);
        let result = build(
            &meta,
            DownloadMode::Video,
            QualityPreference::Best,
            None,
            None,
            Some("gif"),
            WatermarkPreference::Any,
        )
        .unwrap();

        assert_eq!(result.container, "gif");
        assert_eq!(result.convert_to.as_deref(), Some("gif"));
        assert!(result.audio.is_none());
        assert!(!result.needs_merge);
        assert!(!container_holds_video("gif", "h264"));
        assert!(!container_holds_video("mp4", "gif"));
        assert!(!container_holds_audio("gif", "aac"));
    }
}
