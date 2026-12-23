//! Native work runs on the same worker as the guest stages, never in
//! parallel with a timed transfer or an active Play session.
use super::*;
use crate::macos::rosetta;
use anyhow::Context;
use larp_gpu::metal;

/// Also used by Check Metal, which shows detailed native errors locally.
pub(crate) fn metal_stage(stage: Stage, device: &mut String) -> Result<String> {
    match stage {
        Stage::Transfer => metal::check(8, 120).map(|report| {
            device.clone_from(&report.device);
            report.to_string()
        }),
        Stage::Draw => metal::check_draw()
            .map(|name| format!("Both passes matched the CPU reference on {name}.")),
        Stage::Indexed => metal::check_render(),
        Stage::Generated => metal::check_generated_render(),
        Stage::Planes => metal::check_planes(),
        Stage::Lighting => metal::check_lighting(),
        Stage::Sampling => metal::check_sampling(),
        Stage::Textures => metal::check_textures(),
        _ => anyhow::bail!("Expected a Metal check"),
    }
}

fn verify_bundle() -> Result<()> {
    let path = std::env::current_exe()?;
    let app = path.ancestors().nth(3).context("Missing app bundle")?;
    ensure!(
        path.ends_with("Contents/MacOS/causeway")
            && app.extension().is_some_and(|ext| ext == "app"),
        "Run the signed app"
    );
    rosetta::signature(app)
}

impl Controller {
    pub(crate) fn run(
        &self,
        desktop: &Desktop,
        options: Options,
        expected: Option<&str>,
    ) -> Result<View> {
        self.run_with(
            desktop,
            options,
            expected,
            |step, session, profile, report| {
                match step {
                    Stage::Guest(action) => {
                        return self.guest(session, &desktop.dirs, profile, action);
                    }
                    Stage::Signature => verify_bundle()?,
                    Stage::Hardware => report.hardware()?,
                    Stage::Rosetta => ensure!(rosetta::run()?.passed, "Rosetta arithmetic failed"),
                    _ => {
                        let text = metal_stage(step, &mut String::new())?;
                        report.native_count(step, &text)?;
                    }
                }
                Ok(Trial {
                    end: End::Passed,
                    facts: Value::Null,
                })
            },
        )
    }

    pub(crate) fn cli(&self, desktop: &Desktop, options: Options) -> Result<()> {
        let view = self.run(desktop, options, None)?;
        for row in &view.rows {
            println!("{}  {} {}", row.status.to_uppercase(), row.label, row.note);
        }
        println!(
            "Private summary saved to {}",
            self.report(view.id)?.display()
        );
        ensure!(view.passed(), "One or more checks did not pass");
        Ok(())
    }
}
