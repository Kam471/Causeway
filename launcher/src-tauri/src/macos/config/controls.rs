//! Curated Play options backed by the Windows layer's existing switches.
//! No bindings file is required. Keep stored PC preferences inactive in
//! other layouts, and leave the default environment untouched.
use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    #[default]
    Auto,
    Standard,
    Controller,
    Pc,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Controls {
    pub layout: Layout,
    pub throttle: Option<u16>,
    pub trigger_keys: bool,
    pub flight_mouse: bool,
    pub aim_speed: Option<u16>,
    pub vehicle_look: Option<u16>,
    pub map_wheel: bool,
    pub fast_swipe: bool,
    pub raw_thread: bool,
    pub menu_f6: bool,
    pub legacy_wheel: bool,
    pub pad_poll: Option<u8>,
    pub pad_wake: bool,
    pub deadzone: bool,
    pub hide_pointer: bool,
    pub pad_menu: bool,
    pub tune: Option<Tune>,
    pub face: Face,
    pub vibration: Option<u8>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Face {
    #[default]
    Off,
    Ab,
    Xy,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tune {
    pub left: u8,
    pub right: u8,
    pub trigger: u8,
    pub smooth: bool,
}

impl Controls {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.throttle, None | Some(250 | 500 | 1000)),
            "Choose a listed throttle time."
        );
        for speed in [self.aim_speed, self.vehicle_look].into_iter().flatten() {
            ensure!(
                (25..=200).contains(&speed) && speed.is_multiple_of(25),
                "Choose a listed mouse speed."
            );
        }
        ensure!(
            matches!(self.pad_poll, None | Some(2 | 4)),
            "Choose a listed controller polling interval."
        );
        if let Some(tune) = self.tune {
            ensure!(
                tune.left.max(tune.right).max(tune.trigger) <= 90,
                "Choose dead zones between 0% and 90%."
            );
        }
        ensure!(
            self.vibration.is_none_or(|v| v <= 100),
            "Choose vibration between 0% and 100%."
        );
        Ok(())
    }

    pub fn apply(&self, command: &mut Command) {
        // Use integer percentages in the profile. Decimal points in
        // the guest environment stay independent of the system locale.
        let multiplier = |pct: u16| format!("{}.{:02}", pct / 100, pct % 100);
        if self.layout != Layout::Controller
            && let Some(speed) = self.aim_speed
        {
            command.env("LARP_ADS_SENS", multiplier(speed));
        }
        match self.layout {
            Layout::Auto => {}
            Layout::Controller => {
                command.env("LARP_CONTROLS", "pad");
            }
            Layout::Standard => {
                command.env("LARP_CONTROLS", "mnk");
            }
            Layout::Pc => {
                command
                    .env("LARP_KEYBOARD", "1")
                    .env("LARP_BUILTIN_BINDINGS", "1")
                    .env("LARP_KEYBOARD_DRIVING", "1")
                    .env("LARP_FLIGHT_KEYS", "1");
                if let Some(ms) = self.throttle {
                    command.env("LARP_GAS_RISE_MS", ms.to_string());
                }
                if self.trigger_keys {
                    command.env("LARP_TRIGGER_KEYS", "1");
                }
                if self.flight_mouse {
                    command.env("LARP_FLIGHT_MOUSE", "1");
                }
                if let Some(speed) = self.vehicle_look {
                    command.env("LARP_MOUSE_SENS_VEHICLE", multiplier(speed));
                }
                if self.map_wheel {
                    command.env("LARP_MAP_MOUSE", "wheel");
                }
                if self.fast_swipe {
                    command.env("LARP_MOUSE_SWIPE", "1");
                }
                if self.raw_thread {
                    command.env("LARP_MOUSE_RAW_THREAD", "1");
                }
            }
        }
        if self.menu_f6 {
            command.env("LARP_MENU_SHORTCUT", "f6");
        }
        if self.legacy_wheel && self.layout != Layout::Controller {
            command.env("LARP_WHEEL_RELEASE", "0");
        }
        if let Some(ms) = self.pad_poll {
            command.env("LARP_PAD_POLL_MS", ms.to_string());
        }
        if let Some(tune) = self.tune {
            command.env(
                "LARP_PAD_TUNE",
                format!(
                    "{}x{}x{}{}",
                    tune.left,
                    tune.right,
                    tune.trigger,
                    if tune.smooth { "s" } else { "" }
                ),
            );
        }
        if let Some(level) = self.vibration {
            command.env("LARP_PAD_VIBRATION", level.to_string());
        }
        if self.face != Face::Off {
            command.env(
                "LARP_PAD_FACE",
                match self.face {
                    Face::Ab => "ab",
                    Face::Xy => "xy",
                    Face::Both => "both",
                    Face::Off => unreachable!(),
                },
            );
        }
        for (key, yes) in [
            ("LARP_PAD_WAKE", self.pad_wake),
            ("LARP_PAD_DEADZONE", self.deadzone && self.tune.is_none()),
            ("LARP_PAD_HIDES_CURSOR", self.hide_pointer),
            ("LARP_MENU_PAD", self.pad_menu),
        ] {
            if yes {
                command.env(key, "1");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn profile(controls: &Controls) -> BTreeMap<String, String> {
        let mut command = Command::new("unused");
        controls.apply(&mut command);
        assert!(command.get_args().next().is_none());
        command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_str().unwrap().to_owned(),
                    v.unwrap().to_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn mouse_settings_survive_a_layout_change_and_obey_its_scope() {
        let mut controls = Controls {
            aim_speed: Some(75),
            vehicle_look: Some(125),
            map_wheel: true,
            fast_swipe: true,
            raw_thread: true,
            ..Default::default()
        };
        for layout in [
            Layout::Pc,
            Layout::Controller,
            Layout::Auto,
            Layout::Standard,
            Layout::Pc,
        ] {
            controls.layout = layout;
            controls.validate().unwrap();
            let env = profile(&controls);
            assert_eq!(
                env.get("LARP_ADS_SENS").map(String::as_str),
                (layout != Layout::Controller).then_some("0.75")
            );
            for (name, value) in [
                ("LARP_MOUSE_SENS_VEHICLE", "1.25"),
                ("LARP_MAP_MOUSE", "wheel"),
                ("LARP_MOUSE_SWIPE", "1"),
                ("LARP_MOUSE_RAW_THREAD", "1"),
            ] {
                assert_eq!(
                    env.get(name).map(String::as_str),
                    (layout == Layout::Pc).then_some(value)
                );
            }
        }
        for speed in [0, 24, 25, 26, 50, 100, 175, 200, 201, u16::MAX] {
            let expected = matches!(speed, 25 | 50 | 100 | 175 | 200);
            controls.vehicle_look = Some(speed);
            assert_eq!(controls.validate().is_ok(), expected);
            controls.vehicle_look = None;
            controls.aim_speed = Some(speed);
            assert_eq!(controls.validate().is_ok(), expected);
            controls.aim_speed = None;
        }
    }

    #[test]
    fn layouts_are_exclusive_and_preserve_pc_settings() {
        assert!(profile(&Controls::default()).is_empty());
        let mut controls = Controls {
            layout: Layout::Pc,
            throttle: Some(500),
            trigger_keys: true,
            flight_mouse: true,
            ..Default::default()
        };
        let pc = profile(&controls);
        assert_eq!(pc.len(), 7);
        assert_eq!(pc["LARP_GAS_RISE_MS"], "500");
        for key in [
            "LARP_KEYBOARD",
            "LARP_BUILTIN_BINDINGS",
            "LARP_KEYBOARD_DRIVING",
            "LARP_FLIGHT_KEYS",
            "LARP_TRIGGER_KEYS",
            "LARP_FLIGHT_MOUSE",
        ] {
            assert_eq!(pc[key], "1");
        }
        for (layout, value) in [(Layout::Controller, "pad"), (Layout::Standard, "mnk")] {
            controls.layout = layout;
            assert_eq!(
                profile(&controls),
                BTreeMap::from([("LARP_CONTROLS".into(), value.into())])
            );
        }
        controls.layout = Layout::Auto;
        assert!(profile(&controls).is_empty());
        controls.layout = Layout::Pc;
        assert_eq!(profile(&controls), pc);
    }

    #[test]
    fn v55_controls_round_trip_and_preserve_an_earlier_standard_filter() {
        let mut prefs: Controls = serde_json::from_str(r#"{"deadzone": true}"#).unwrap();
        assert_eq!(profile(&prefs)["LARP_PAD_DEADZONE"], "1");
        assert!(prefs.tune.is_none() && prefs.vibration.is_none() && prefs.face == Face::Off);
        let custom = Tune {
            left: 8,
            right: 12,
            trigger: 4,
            smooth: true,
        };
        for (face, code) in [(Face::Ab, "ab"), (Face::Xy, "xy"), (Face::Both, "both")] {
            prefs.face = face;
            prefs.vibration = Some(0);
            prefs.tune = Some(custom);
            prefs.validate().unwrap();
            assert_eq!(
                serde_json::from_str::<Controls>(&serde_json::to_string(&prefs).unwrap()).unwrap(),
                prefs
            );
            let env = profile(&prefs);
            assert_eq!(env["LARP_PAD_TUNE"], "8x12x4s");
            assert_eq!(env["LARP_PAD_FACE"], code);
            assert_eq!(env["LARP_PAD_VIBRATION"], "0");
            assert!(!env.contains_key("LARP_PAD_DEADZONE"));
        }
        prefs.tune = Some(Tune {
            left: 0,
            right: 90,
            trigger: 90,
            smooth: false,
        });
        assert_eq!(profile(&prefs)["LARP_PAD_TUNE"], "0x90x90");
        for invalid in [
            Tune { left: 91, ..custom },
            Tune {
                right: 91,
                ..custom
            },
            Tune {
                trigger: 91,
                ..custom
            },
        ] {
            prefs.tune = Some(invalid);
            assert!(prefs.validate().is_err());
        }
        prefs.tune = None;
        assert_eq!(profile(&prefs)["LARP_PAD_DEADZONE"], "1");
        prefs.vibration = Some(101);
        assert!(prefs.validate().is_err());
        assert!(serde_json::from_str::<Controls>(r#"{"face": "other"}"#).is_err());
    }

    #[test]
    fn an_alternate_menu_key_is_independent_of_mouse_layout() {
        for layout in [
            Layout::Auto,
            Layout::Standard,
            Layout::Pc,
            Layout::Controller,
        ] {
            let prefs = Controls {
                layout,
                menu_f6: true,
                legacy_wheel: true,
                ..Default::default()
            };
            let env = profile(&prefs);
            assert_eq!(env["LARP_MENU_SHORTCUT"], "f6");
            assert_eq!(
                env.get("LARP_WHEEL_RELEASE").map(String::as_str),
                (layout != Layout::Controller).then_some("0")
            );
        }
    }

    #[test]
    fn polling_defaults_to_normal_and_only_accepts_guest_burst_rates() {
        let mut prefs: Controls = serde_json::from_str("{}").unwrap();
        assert!(prefs.pad_poll.is_none());
        assert!(!profile(&prefs).contains_key("LARP_PAD_POLL_MS"));
        for ms in [0, 1, 2, 3, 4, 8, 250] {
            prefs.pad_poll = Some(ms);
            assert_eq!(prefs.validate().is_ok(), matches!(ms, 2 | 4));
            if prefs.validate().is_ok() {
                assert_eq!(profile(&prefs)["LARP_PAD_POLL_MS"], ms.to_string());
            }
        }
    }

    #[test]
    fn controller_options_and_timing_are_bounded() {
        let mut controls = Controls {
            pad_menu: true,
            pad_wake: true,
            deadzone: true,
            hide_pointer: true,
            ..Default::default()
        };
        let env = profile(&controls);
        assert_eq!(env.len(), 4);
        for key in [
            "LARP_PAD_WAKE",
            "LARP_PAD_DEADZONE",
            "LARP_PAD_HIDES_CURSOR",
            "LARP_MENU_PAD",
        ] {
            assert_eq!(env[key], "1");
        }
        for ms in [0, 250, 500, 1000, 2000, 65535] {
            controls.throttle = Some(ms);
            assert_eq!(controls.validate().is_ok(), matches!(ms, 250 | 500 | 1000));
        }
        assert!(serde_json::from_str::<Controls>(r#"{"layout":"arbitrary"}"#).is_err());
        assert!(serde_json::from_str::<Controls>(r#"{"path":"wrong"}"#).is_err());
    }
}
