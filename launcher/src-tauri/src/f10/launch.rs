//! Windows-only script readers for Play and shader preparation.
use crate::model::{Daily, State};

fn value(daily: &Daily, state: &State, key: &str) -> Option<String> {
    state
        .effective(daily, key)
        .filter(|s| s.on)
        .map(|v| v.val.trim().trim_matches(['\'', '"']).trim().to_owned())
}

fn enabled(daily: &Daily, state: &State) -> bool {
    daily.layer >= 56
        && !value(daily, state, "LARP_F10_ORDER")
            .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
}

pub fn launcher_wins(daily: &Daily, state: &State) -> bool {
    enabled(daily, state) && value(daily, state, "LARP_LAUNCHER_WINS").as_deref() == Some("1")
}

pub fn supported(daily: &Daily, state: &State) -> bool {
    if !enabled(daily, state) || launcher_wins(daily, state) {
        return false;
    }
    // Don't offer an editor for the local folder when a script targets
    // a different folder. The catalog never receives a caller-supplied path.
    if let Some(data) = state.effective(daily, "LARP_DATA_DIR")
        && (!data.on
            || !data
                .val
                .trim()
                .eq_ignore_ascii_case("Join-Path $here 'data'"))
    {
        return false;
    }
    template_at(&daily.lines, reader()).is_some() || legacy(&daily.lines).is_some()
}

// Two earlier Causeway templates share the row table but differ in
// how they pick a file and release overrides. Match the entire block.
// Leave user-written readers alone. Only change the transient run copy.
const HEADER: &str = r###"if ($env:LARP_LAUNCHER_WINS -ne '1') {
  $rowVars = @{ resolution='LARP_RESOLUTION'; frame_rate='LARP_FRAME_RATE'; upscaler='LARP_UPSCALER'; upscaler_mode='LARP_UPSCALER_SCALE';
    upscaler_sharpening='LARP_SHARPENING'; frame_generation='LARP_FRAME_GENERATION'; frame_generator='LARP_FRAME_GENERATOR'; fullscreen='LARP_FULLSCREEN';
    mfg_unlocker='LARP_MFG_UNLOCKER_SETTING'; keyboard_prompts='LARP_KEY_PROMPTS'; ds_haptics='LARP_DS_HAPTICS'; haptics_gain='LARP_HAPTICS_GAIN_DB';
    ds_trigger_rumble='LARP_DS_TRIGGER_RUMBLE'; pad_rumble='LARP_RUMBLE'; vehicle_camera='LARP_VEHICLE_AUTO_CENTER'; ray_tracing='LARP_RAY_TRACING';
    graphics='LARP_GRAPHICS'; reflex='LARP_REFLEX'; texture_detail='LARP_TEXTURE_DETAIL'; first_person='LARP_FIRST_PERSON';
    first_person_fov='LARP_FIRST_PERSON_FOV'; ultrawide_hud='LARP_ULTRAWIDE_HUD'; exit_game='LARP_EXIT_GAME'; pad_hides_cursor='LARP_PAD_HIDES_CURSOR' }
  $dataDir = if ($env:LARP_DATA_DIR) { $env:LARP_DATA_DIR } else { Join-Path $env:LOCALAPPDATA 'larp\data' }"###;
const EARLY: &str = r###"  $ini = Get-ChildItem -LiteralPath $dataDir -Filter settings.ini -Recurse -Depth 1 -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($ini) {
    foreach ($line in Get-Content -LiteralPath $ini.FullName) {
      if ($line -match '^\s*([a-z0-9_]+)\s*=\s*(.+?)\s*$' -and $rowVars.ContainsKey($Matches[1]) -and $Matches[2] -ne 'default') {
        $v = $rowVars[$Matches[1]]
        if (Test-Path "env:$v") { Remove-Item "env:$v"; Write-Host "in-game choice $($Matches[1]) = $($Matches[2]) wins over $v" }
      }
    }
  }
}"###;
const RECENT: &str = r###"  $ini = Get-ChildItem -LiteralPath $dataDir -Filter settings.ini -Recurse -Depth 1 -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if ($ini) {
    foreach ($line in Get-Content -LiteralPath $ini.FullName -Encoding UTF8) {
      if ($line -match '^\s*([a-z0-9_]+)\s*=\s*(.+?)\s*$') {
        $row = $Matches[1]; $raw = $Matches[2]
        # mirror the launcher's parser: strip a trailing comment, surrounding quotes and spaces before comparing to default
        $val = ($raw -replace '\s*[;#].*$', '').Trim().Trim('"', "'").Trim()
        if ($rowVars.ContainsKey($row) -and $val -ne '' -and $val -ne 'default') {
          $v = $rowVars[$row]
          if (Test-Path "env:$v") { Remove-Item "env:$v"; Write-Host "in-game choice $row = $raw wins over $v" }
        }
      }
    }
  }
}"###;
const PACKAGED: &str = include_str!("../../../../package/play/bin/launch.ps1");

fn reader() -> &'static str {
    PACKAGED
        .split_once("# causeway: f10-begin")
        .expect("F10 reader starts")
        .1
        .split_once("# causeway: f10-end")
        .expect("F10 reader ends")
        .0
        .trim()
}

fn template_at(lines: &[String], block: &str) -> Option<usize> {
    let expected: Vec<_> = block.lines().collect();
    lines
        .windows(expected.len())
        .position(|w| w.iter().zip(&expected).all(|(l, r)| l.trim() == r.trim()))
}

fn legacy(lines: &[String]) -> Option<(usize, usize)> {
    let start = template_at(lines, HEADER)?;
    let tail = start + HEADER.lines().count();
    for old in [EARLY, RECENT] {
        if template_at(&lines[tail..], old) == Some(0) {
            return Some((start, tail + old.lines().count()));
        }
    }
    None
}

pub fn upgrade_run(lines: &mut Vec<String>, daily: &Daily, state: &State) {
    if supported(daily, state)
        && let Some((from, to)) = legacy(lines)
    {
        lines.splice(from..to, reader().lines().map(str::to_owned));
    }
}

/// Prepare cuts off before the normal Play reader. Run the same trusted
/// selection here, without copying a single line from the startup tail.
pub fn prepare_choices(daily: &Daily, state: &State) -> Vec<String> {
    let mut lines = crate::model::rewrite(daily, state).0;
    if !supported(daily, state) {
        return lines;
    }
    let Some(cut) = lines
        .iter()
        .position(|l| l.trim_start().starts_with(crate::precompile::MARKER))
    else {
        return lines;
    };
    if legacy(&lines[..cut]).is_some() {
        upgrade_run(&mut lines, daily, state);
    } else if template_at(&lines[..cut], reader()).is_none() {
        lines.splice(cut..cut, reader().lines().map(str::to_owned));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    // Checkout uses CRLF for the package and LF for Rust. Run copies
    // and preparation scripts below are assembled from logical lines.
    fn reader_lines() -> String {
        reader().lines().collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn packaged_and_recognised_earlier_readers_share_order_without_editing_the_daily_script() {
        let state = State::default();
        let mut shipped = Daily::parse(PACKAGED);
        shipped.layer = 56;
        assert!(supported(&shipped, &state));
        for old in [EARLY, RECENT] {
            let script =
                format!("head\n$env:LARP_DATA_DIR = Join-Path $here 'data'\n{HEADER}\n{old}\ntail");
            let mut daily = Daily::parse(&script);
            daily.layer = 56;
            assert!(supported(&daily, &state));
            let mut copy = daily.lines.clone();
            upgrade_run(&mut copy, &daily, &state);
            assert_eq!(
                copy.join("\n"),
                script.replace(&format!("{HEADER}\n{old}"), &reader_lines())
            );
            assert_eq!(daily.lines.join("\n"), script);
            assert!(copy.iter().any(|s| s.contains("LastWriteTimeUtc")));
            daily.layer = 55;
            assert!(!supported(&daily, &state));
            let mut other = Daily::parse(&script.replace("Get-Content", "Read-UserData"));
            other.layer = 56;
            assert!(!supported(&other, &state));
            let mut foreign =
                Daily::parse(&script.replace("Join-Path $here 'data'", "\"different-folder\""));
            foreign.layer = 56;
            assert!(!supported(&foreign, &state));
        }
        assert!(RECENT.contains("-Encoding UTF8"));
        assert!(EARLY.contains("$Matches[2] -ne 'default'"));
    }

    #[test]
    fn shader_preparation_keeps_the_same_choices_without_running_the_startup_tail() {
        let marker = crate::precompile::MARKER;
        let state = State::default();
        let legacy = format!("{HEADER}\n{RECENT}");
        for block in [legacy.as_str(), reader()] {
            for early in [true, false] {
                let body = if early {
                    format!("{block}\n{marker}")
                } else {
                    format!("{marker}\n{block}")
                };
                let mut daily = Daily::parse(&format!(
                    "$env:LARP_FRAME_RATE = \"30\"\n& multiplayer.ps1\n{body}\nWrite-Host tail-only"
                ));
                daily.layer = 56;
                let get = |daily: &Daily| {
                    let lines = prepare_choices(daily, &state);
                    crate::precompile::script_lines(&lines, &[], "larp.exe")
                        .unwrap()
                        .join("\n")
                };
                let prepared = get(&daily);
                assert_eq!(prepared.matches(&reader_lines()).count(), 1);
                assert!(prepared.contains("$env:LARP_FRAME_RATE"));
                assert!(!prepared.contains("multiplayer.ps1"));
                assert!(!prepared.contains("tail-only"));
                assert_eq!(prepared.matches("Start-Process").count(), 1);
                assert!(prepared.contains("'precompile'"));
                if !early {
                    daily.layer = 55;
                    assert!(!get(&daily).contains("LastWriteTimeUtc"));
                }
            }
        }
    }
}
