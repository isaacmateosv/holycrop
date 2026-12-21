//! `.holycrop.json` profiles: a portable, versioned description of a venue, camera or stream
//! setup — Red Zone, aspect ratio, detector, tracker, subject lock, gimbal physics, scene cuts
//! and output encoding.
//!
//! Profiles never contain secrets: there are no fields for cookies, headers or credentials, so
//! nothing session-private can be serialized into them by construction.

use std::fs;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::analyzer::AnalyzerSettings;
use crate::detect::DetectorSettings;
use crate::fsutil::write_atomic;
use crate::geometry::{
    AspectRatio, CropShape, GeometryError, NormRect, Size, ViewportGeometry, floor_even,
    output_size, round_even,
};
use crate::gimbal::GimbalParams;
use crate::render::ScaleQuality;
use crate::scene_cut::SceneCutParams;
use crate::schema::{self, Migration, SchemaError};
use crate::subject::SubjectSettings;
use crate::track::TrackerSettings;

/// Current profile schema version.
pub const PROFILE_SCHEMA_VERSION: u32 = 1;
/// File name suffix of profiles.
pub const PROFILE_SUFFIX: &str = ".holycrop.json";
/// Migrations from older schema versions (`MIGRATIONS[i]` upgrades `i + 1` → `i + 2`).
const MIGRATIONS: &[Migration] = &[];

/// Hardware video encoder preference; `Auto` picks the platform encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum EncoderPreference {
    #[default]
    Auto,
    /// Apple VideoToolbox (macOS).
    VideoToolbox,
    /// NVIDIA NVENC.
    Nvenc,
    /// AMD AMF.
    Amf,
    /// Intel Quick Sync.
    Qsv,
    /// VA-API (Linux).
    Vaapi,
    /// Software x264 (only in GPL builds of FFmpeg, such as most system installs).
    X264,
    /// Software OpenH264 (the bundled LGPL FFmpeg's software encoder).
    #[serde(rename = "openh264")]
    OpenH264,
}

/// How audio is handled in exports and recordings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AudioMode {
    /// Copy the source audio stream untouched.
    #[default]
    Passthrough,
    /// Re-encode to AAC (needed when the source codec does not fit the container).
    Aac,
    /// Drop audio.
    None,
}

/// Output and encoding settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct OutputSettings {
    /// Short edge of the output in pixels; the long edge follows the aspect ratio
    /// (1080 → 1080×1920 at 9:16, 1920×1080 at 16:9). Ignored when `resolution` is set.
    pub width: u32,
    /// Fixed output size (a standard resolution such as 1920×1080). The crop takes its shape,
    /// overriding the aspect ratio; `None` sizes the output from the aspect and `width`.
    pub resolution: Option<Size>,
    /// Optional frame-rate cap for live output and exports.
    pub fps_cap: Option<u32>,
    pub scale_quality: ScaleQuality,
    pub encoder: EncoderPreference,
    pub bitrate_kbps: u32,
    pub audio: AudioMode,
    /// Audio delay relative to video (positive delays audio).
    pub audio_offset_ms: i32,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            width: 1080,
            resolution: None,
            fps_cap: None,
            scale_quality: ScaleQuality::Balanced,
            encoder: EncoderPreference::Auto,
            bitrate_kbps: 12_000,
            audio: AudioMode::Passthrough,
            audio_offset_ms: 0,
        }
    }
}

/// A complete Holy Crop setup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    pub name: String,
    pub description: String,
    /// The Red Zone, normalized to the input canvas.
    pub red_zone: NormRect,
    pub aspect: AspectRatio,
    pub detector: DetectorSettings,
    pub tracker: TrackerSettings,
    pub subject: SubjectSettings,
    pub gimbal: GimbalParams,
    pub scene_cut: SceneCutParams,
    pub output: OutputSettings,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: String::from("Default"),
            description: String::new(),
            red_zone: NormRect::FULL,
            aspect: AspectRatio::Portrait9x16,
            detector: DetectorSettings::default(),
            tracker: TrackerSettings::default(),
            subject: SubjectSettings::default(),
            gimbal: GimbalParams::default(),
            scene_cut: SceneCutParams::default(),
            output: OutputSettings::default(),
        }
    }
}

/// The on-disk document: the profile plus its schema version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProfileDocument {
    pub schema_version: u32,
    #[serde(flatten)]
    pub profile: Profile,
}

#[derive(Debug, Error)]
pub enum ProfileError {
    #[error("invalid profile JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Schema(#[from] SchemaError),
    #[error("invalid Red Zone: {0}")]
    Geometry(#[from] GeometryError),
    #[error("output width {0} is outside 144..=4320")]
    OutputWidth(u32),
    #[error("cannot access {}: {source}", .path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl Profile {
    /// Checks the fields that cannot be repaired silently.
    pub fn validate(&self) -> Result<(), ProfileError> {
        self.red_zone.validate()?;
        if !(144..=4320).contains(&self.output.width) {
            return Err(ProfileError::OutputWidth(self.output.width));
        }
        Ok(())
    }

    /// Copy with tunables clamped into their supported ranges.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.red_zone = self.red_zone.sanitized();
        self.gimbal = self.gimbal.sanitized();
        self.detector = self.detector.sanitized();
        self.subject.cast = std::mem::take(&mut self.subject.cast).sanitized();
        self.subject.color_lock = self.subject.color_lock.map(|mut lock| {
            lock.range = lock.range.sanitized();
            lock.min_ratio = if lock.min_ratio.is_finite() {
                lock.min_ratio.clamp(0.01, 1.0)
            } else {
                0.12
            };
            lock
        });
        self
    }

    /// A fixed output resolution, made even and kept within 16..=7680 pixels per side.
    pub fn fixed_resolution(&self) -> Option<Size> {
        self.output.resolution.map(|s| {
            let side = |v: u32| floor_even(v.clamp(16, 7680));
            Size::new(side(s.width), side(s.height))
        })
    }

    /// Shape of the Green viewport: the fixed resolution's ratio when one is set, otherwise the
    /// aspect ratio (free form follows the Red Zone).
    pub fn crop_shape(&self) -> CropShape {
        match self.fixed_resolution() {
            Some(size) => CropShape::Ratio(f64::from(size.width) / f64::from(size.height)),
            None => self.aspect.into(),
        }
    }

    /// Output frame size (even dimensions) for a resolved geometry.
    pub fn output_size_for(&self, geometry: &ViewportGeometry) -> Size {
        if let Some(size) = self.fixed_resolution() {
            return size;
        }
        let ratio = self
            .aspect
            .value()
            .unwrap_or_else(|| geometry.crop_w() / geometry.crop_h().max(1.0));
        output_size(ratio, self.output.width)
    }

    /// The camera size that gives this output full detail (no upscaling), assuming a 16:9
    /// camera: the crop the Red Zone and shape take from it must be at least the output size.
    /// Capped at 8K.
    pub fn capture_target(&self) -> Size {
        const REF: Size = Size::new(1920, 1080);
        let Ok(geometry) = ViewportGeometry::resolve(REF, self.red_zone, self.crop_shape()) else {
            return REF;
        };
        let out = self.output_size_for(&geometry);
        let k = (f64::from(out.width) / geometry.crop_w().max(1.0))
            .max(f64::from(out.height) / geometry.crop_h().max(1.0))
            .clamp(0.1, 4.0);
        Size::new(
            round_even(f64::from(REF.width) * k),
            round_even(f64::from(REF.height) * k),
        )
    }

    /// Output frame size when the source is not known yet (free form assumes a 16:9 zone).
    pub fn nominal_output_size(&self) -> Size {
        if let Some(size) = self.fixed_resolution() {
            return size;
        }
        output_size(self.aspect.value().unwrap_or(16.0 / 9.0), self.output.width)
    }

    /// Settings for an [`crate::analyzer::Analyzer`].
    pub fn analyzer_settings(&self) -> AnalyzerSettings {
        AnalyzerSettings {
            detector: self.detector.clone(),
            tracker: self.tracker,
            subject: self.subject.clone(),
            scene_cut: self.scene_cut,
        }
    }

    /// Serializes to pretty JSON with the current schema version.
    pub fn to_json(&self) -> Result<String, ProfileError> {
        let document = ProfileDocument {
            schema_version: PROFILE_SCHEMA_VERSION,
            profile: self.clone(),
        };
        Ok(serde_json::to_string_pretty(&document)?)
    }

    /// Parses, migrates, sanitizes and validates a profile document.
    pub fn from_json(text: &str) -> Result<Self, ProfileError> {
        let raw: serde_json::Value = serde_json::from_str(text)?;
        let upgraded = schema::upgrade(raw, "profile", PROFILE_SCHEMA_VERSION, MIGRATIONS)?;
        let document: ProfileDocument = serde_json::from_value(upgraded)?;
        let profile = document.profile.sanitized();
        profile.validate()?;
        Ok(profile)
    }

    pub fn load(path: &Path) -> Result<Self, ProfileError> {
        let text = fs::read_to_string(path).map_err(|source| ProfileError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_json(&text)
    }

    /// Saves atomically (never leaves a half-written profile behind).
    pub fn save(&self, path: &Path) -> Result<(), ProfileError> {
        self.validate()?;
        let json = self.to_json()?;
        write_atomic(path, json.as_bytes()).map_err(|source| ProfileError::Io {
            path: path.to_path_buf(),
            source,
        })
    }
}

/// JSON Schema of the profile document (published in `schemas/`).
pub fn profile_json_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(ProfileDocument)).unwrap_or(serde_json::Value::Null)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::color::{HsvRange, rgb_to_hsv};
    use crate::subject::{ColorLock, FallbackAction};

    #[test]
    fn round_trips_through_json() {
        let mut profile = Profile {
            name: String::from("Sunday Main Camera"),
            ..Profile::default()
        };
        profile.red_zone = NormRect::new(0.05, 0.1, 0.9, 0.7).unwrap();
        profile.aspect = AspectRatio::Portrait4x5;
        profile.subject.fallback.action = FallbackAction::HomeAnchor;
        profile.subject.color_lock = Some(ColorLock {
            range: HsvRange::from_sample(rgb_to_hsv([240, 200, 30])),
            min_ratio: 0.15,
        });
        let json = profile.to_json().unwrap();
        assert!(json.contains("\"schemaVersion\": 1"));
        assert!(json.contains("\"redZone\""));
        assert_eq!(Profile::from_json(&json).unwrap(), profile);
    }

    #[test]
    fn partial_documents_fill_in_defaults() {
        let profile =
            Profile::from_json(r#"{"schemaVersion": 1, "name": "Minimal", "aspect": "1:1"}"#)
                .unwrap();
        assert_eq!(profile.name, "Minimal");
        assert_eq!(profile.aspect, AspectRatio::Square);
        assert_eq!(profile.gimbal, GimbalParams::default());
        assert_eq!(profile.nominal_output_size(), Size::new(1080, 1080));
    }

    #[test]
    fn out_of_range_tunables_are_sanitized() {
        let text = json!({"schemaVersion": 1, "gimbal": {"deadzone": 9.0}, "detector": {"confidence": -3.0}}).to_string();
        let profile = Profile::from_json(&text).unwrap();
        assert_eq!(profile.gimbal.deadzone, 0.45);
        assert_eq!(profile.detector.confidence, 0.01);
    }

    #[test]
    fn invalid_documents_are_rejected_with_reasons() {
        assert!(matches!(
            Profile::from_json("{not json"),
            Err(ProfileError::Json(_))
        ));
        assert!(matches!(
            Profile::from_json(r#"{"schemaVersion": 99}"#),
            Err(ProfileError::Schema(SchemaError::FutureVersion { .. }))
        ));
        assert!(matches!(
            Profile::from_json(r#"{"schemaVersion": 1, "output": {"width": 10}}"#),
            Err(ProfileError::OutputWidth(10))
        ));
        assert!(matches!(
            Profile::from_json(r#"{"aspect": "2:1"}"#),
            Err(ProfileError::Json(_))
        ));
    }

    #[test]
    fn saves_and_loads_atomically() {
        let dir = std::env::temp_dir().join(format!("holycrop-profile-{}", std::process::id()));
        let path = dir.join(format!("Overnight_Clips{PROFILE_SUFFIX}"));
        let profile = Profile {
            name: String::from("Overnight Clips"),
            ..Profile::default()
        };
        profile.save(&path).unwrap();
        assert_eq!(Profile::load(&path).unwrap(), profile);
        assert!(matches!(
            Profile::load(&dir.join("missing.json")),
            Err(ProfileError::Io { .. })
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn profiles_have_no_place_for_secrets() {
        let json = Profile::default().to_json().unwrap().to_lowercase();
        for forbidden in ["cookie", "header", "password", "token"] {
            assert!(
                !json.contains(forbidden),
                "profile JSON mentions {forbidden}"
            );
        }
    }

    #[test]
    fn fixed_resolution_sets_the_shape_and_size() {
        let mut profile = Profile::default();
        profile.output.resolution = Some(Size::new(1921, 1080));
        let geometry =
            ViewportGeometry::resolve(Size::new(3840, 2160), NormRect::FULL, profile.crop_shape())
                .unwrap();
        assert_eq!(geometry.crop, Size::new(3840, 2160));
        assert_eq!(profile.output_size_for(&geometry), Size::new(1920, 1080));
    }

    #[test]
    fn free_form_output_follows_the_zone() {
        let profile = Profile {
            aspect: AspectRatio::Free,
            red_zone: NormRect::new(0.0, 0.0, 1.0, 0.5).unwrap(),
            ..Profile::default()
        };
        let geometry = ViewportGeometry::resolve(
            Size::new(1920, 1080),
            profile.red_zone,
            profile.crop_shape(),
        )
        .unwrap();
        assert_eq!(geometry.crop, Size::new(1920, 540));
        // Short edge 1080: a 32:9 zone gives 3840×1080.
        assert_eq!(profile.output_size_for(&geometry), Size::new(3840, 1080));
    }

    #[test]
    fn capture_target_asks_for_enough_camera_detail() {
        // 9:16 at 1080×1920 from a full-height zone needs a 1920-pixel-tall camera.
        assert_eq!(Profile::default().capture_target(), Size::new(3414, 1920));
        // 16:9 at 1920×1080 from the whole picture is native at 1080p.
        let wide = Profile {
            aspect: AspectRatio::Landscape16x9,
            ..Profile::default()
        };
        assert_eq!(wide.capture_target(), Size::new(1920, 1080));
        // A 4K horizontal output wants a 4K camera.
        let mut uhd = wide.clone();
        uhd.output.resolution = Some(Size::new(3840, 2160));
        assert_eq!(uhd.capture_target(), Size::new(3840, 2160));
    }

    #[test]
    fn landscape_profile_outputs_full_hd() {
        let profile = Profile {
            aspect: AspectRatio::Landscape16x9,
            ..Profile::default()
        };
        assert_eq!(profile.nominal_output_size(), Size::new(1920, 1080));
    }

    /// Keeps `schemas/profile.v1.schema.json` in sync; regenerate with
    /// `UPDATE_SCHEMAS=1 cargo test -p holycrop-core schema_file`.
    #[test]
    fn schema_file_is_up_to_date() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/profile.v1.schema.json");
        let generated = serde_json::to_string_pretty(&profile_json_schema()).unwrap() + "\n";
        if std::env::var_os("UPDATE_SCHEMAS").is_some() {
            write_atomic(&path, generated.as_bytes()).unwrap();
        }
        let committed = fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            committed, generated,
            "run `UPDATE_SCHEMAS=1 cargo test -p holycrop-core schema_file`"
        );
    }
}
