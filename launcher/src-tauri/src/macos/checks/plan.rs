//! The batch accepts check groups, never command lines or game actions.
use super::*;
use std::{collections::HashSet, ffi::OsString};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {
    pub rosetta: bool,
    pub wine: bool,
    pub loader: bool,
    pub audio: bool,
    pub graphics: bool,
}

impl Options {
    pub(crate) fn parse(args: &[OsString]) -> Result<Self> {
        let mut seen = HashSet::new();
        let mut options = Self::default();
        for arg in args {
            ensure!(seen.insert(arg), "Duplicate check option.");
            match arg.to_str() {
                Some("--rosetta") => options.rosetta = true,
                Some("--wine") => options.wine = true,
                Some("--loader") => options.loader = true,
                Some("--audio") => options.audio = true,
                Some("--graphics") => options.graphics = true,
                _ => anyhow::bail!(
                    "Expected --checks [--rosetta] [--wine [--loader] [--audio] [--graphics]]"
                ),
            }
        }
        options.plan()?;
        Ok(options)
    }

    pub(super) fn plan(self) -> Result<Vec<Stage>> {
        ensure!(
            self.wine || !(self.loader || self.audio || self.graphics),
            "Choose Wine before adding guest checks."
        );
        let mut steps = vec![Stage::Signature, Stage::Hardware];
        steps.extend(METAL);
        if self.rosetta {
            steps.push(Stage::Rosetta);
        }
        if self.wine {
            let mut guest = |a| steps.push(Stage::Guest(a));
            guest(Action::Check);
            guest(Action::Runtime);
            if self.loader {
                guest(Action::Loader);
            }
            guest(Action::Files);
            guest(Action::Memory);
            guest(Action::Devices);
            guest(Action::Gamepads);
            if self.audio {
                guest(Action::Audio);
                guest(Action::Spatial);
            }
            if self.graphics {
                guest(Action::Graphics);
            }
        }
        Ok(steps)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Signature,
    Hardware,
    Transfer,
    Draw,
    Indexed,
    Generated,
    Planes,
    Lighting,
    Sampling,
    Textures,
    Rosetta,
    Guest(Action),
}

pub(crate) const METAL: [Stage; 8] = [
    Stage::Transfer,
    Stage::Draw,
    Stage::Indexed,
    Stage::Generated,
    Stage::Planes,
    Stage::Lighting,
    Stage::Sampling,
    Stage::Textures,
];

impl Stage {
    /// The step keys match compare.mjs, which rejects unknown rows.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Signature => "App signature",
            Self::Hardware => "Hardware",
            Self::Transfer => "Texture transfer",
            Self::Draw => "Draw",
            Self::Indexed => "Indexed rendering",
            Self::Generated => "GPU-generated draws",
            Self::Planes => "UI composition",
            Self::Lighting => "Packed lighting",
            Self::Sampling => "Sample offsets",
            Self::Textures => "Textures",
            Self::Rosetta => "Rosetta arithmetic",
            Self::Guest(action) => match action {
                Action::Check => "Wine paths",
                Action::Runtime => "Wine runtime",
                Action::Loader => "Wine loader",
                Action::Files => "Wine files",
                Action::Memory => "Wine memory",
                Action::Devices => "Wine devices",
                Action::Gamepads => "Wine gamepads",
                Action::Audio => "Wine audio",
                Action::Spatial => "Wine spatial",
                Action::Graphics => "Wine graphics",
                Action::Translate
                | Action::PrepareUsed
                | Action::PrepareAll
                | Action::Preflight
                | Action::Play => unreachable!("game action in checks"),
            },
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Transfer => "Transfers",
            Self::Draw => "Offscreen draw",
            Self::Textures => "Texture uploads and sampling",
            Self::Guest(action) => match action {
                Action::Check => "Startup and paths",
                Action::Runtime => "CPU and threads",
                Action::Loader => "Image loader",
                Action::Files => "File access",
                Action::Memory => "Memory",
                Action::Devices => "Audio and input",
                Action::Gamepads => "Apple controllers",
                Action::Audio => "Silent playback",
                Action::Spatial => "Spatial audio",
                Action::Graphics => "D3D12 frame",
                _ => self.key(),
            },
            _ => self.key(),
        }
    }

    // Metadata can suggest a setup mismatch. Capability and rendering
    // checks still decide the result, even on a custom Wine distribution.
    pub(super) fn runtime_note(self, facts: &Value) -> Option<&'static str> {
        match self {
            Self::Guest(Action::Runtime) if facts["translationHint"] == "CrossArch" => {
                Some("Wine loaded CrossArch. Review the CPU check for this translator.")
            }
            Self::Guest(Action::Graphics)
                if facts["profile"] == "D3DMetal"
                    && (facts["d3d12Provider"] == "vkd3d"
                        || facts["d3d12CoreProvider"] == "vkd3d") =>
            {
                Some(
                    "A loaded D3D12 library reports vkd3d. Check the D3DMetal selection in your Wine setup.",
                )
            }
            _ => None,
        }
    }

    pub(super) fn passed_note(self, facts: &Value) -> String {
        if self != Self::Guest(Action::Spatial) || facts["stereoMix"] != false {
            return self.runtime_note(facts).unwrap_or("").to_owned();
        }
        let mut notes = Vec::new();
        if let (Some(total), Some(done)) = (
            facts["retryAttempts"].as_u64(),
            facts["retrySuccesses"].as_u64(),
        ) && total > 0
            && done <= total
            && total <= 144
            && done <= 48
        {
            notes.push(format!("Wine retries recovered {done} of {total} updates."));
        }
        if let (Some(events), Some(streak)) = (
            facts["fullBufferEvents"].as_u64(),
            facts["longestDeferralRun"].as_u64(),
        ) && streak > 0
            && streak <= events
            && events <= 96
        {
            notes.push(format!("Full buffer on {events} events, up to {streak} in a row. Listen for gaps during Play."));
        }
        notes.join(" ")
    }

    pub(super) fn failure(self, facts: &Value) -> &'static str {
        if let Some(note) = self.runtime_note(facts) {
            return note;
        }
        match self {
            Self::Signature => "Use a freshly built, signed copy of Causeway.app.",
            Self::Hardware => "No usable Metal device was reported. Check Mac setup.",
            Self::Rosetta => "Check Rosetta in Mac setup and confirm the helper was included.",
            Self::Guest(Action::Check) => "Recheck the package and Wine drive mappings.",
            Self::Guest(Action::Runtime) => "Check Rosetta and the 64-bit Wine installation.",
            Self::Guest(Action::Loader) => "Use a guest built with the image loader fixture.",
            Self::Guest(Action::Files) => "Check Wine access to both the data and cache folders.",
            Self::Guest(Action::Audio) => "Check the default output and repeat Silent playback.",
            Self::Guest(Action::Spatial) if facts["stopStage"] == "room" => {
                "Wine could not free an audio packet in time. Check Silent playback, then try Stereo for spatial audio."
            }
            Self::Guest(Action::Spatial) => {
                "Try Stereo for spatial audio if Silent playback works."
            }
            Self::Guest(Action::Graphics)
                if facts["lightCopyTexels"] == 24192
                    && facts["profile"] == "D3DMetal"
                    && facts["lightCastTexels"].as_u64().is_some_and(|n| n < 24192) =>
            {
                "The direct view differs. Try Copy packed lighting under D3DMetal."
            }
            Self::Guest(Action::Graphics)
                if facts["d32CopyClear"] == true && facts["d24CopyClear"] == false =>
            {
                "D24 copies failed. Check the graphics runtime version."
            }
            Self::Guest(Action::Graphics) => {
                "Review the graphics capabilities and failed passes in the private log."
            }
            Self::Guest(_) => "Repeat this test from Play and review the private log.",
            _ => "Run Check Metal from Play and open Results for details.",
        }
    }
}
