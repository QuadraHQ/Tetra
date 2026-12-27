use serde_json::{Map, Value};

use super::field::{Setting, choice};
use crate::user_settings::Kind::{self, Bool, Float, Token, Vector};

const COUNT: usize = 38;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct InGame([usize; COUNT]);

impl Default for InGame {
    fn default() -> Self {
        Self([0; COUNT])
    }
}

struct Property {
    kind: Kind,
    names: &'static [&'static str],
    values: &'static [&'static str],
}

fn slot<const INDEX: usize>(settings: &mut InGame) -> &mut usize {
    &mut settings.0[INDEX]
}

const TOGGLE: &[&str] = &["in roblox", "on", "off"];
const TOGGLE_VALUES: &[&str] = &["true", "false"];
const PERCENT: &[&str] = &["in roblox", "0%", "10%", "20%", "30%", "40%", "50%", "60%", "70%", "80%", "90%", "100%"];
const FRACTIONS: &[&str] = &["0", "0.1", "0.2", "0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9", "1"];
const VOICE_PERCENT: &[&str] = &["in roblox", "0%", "25%", "50%", "75%", "100%", "150%", "200%"];
const VOICE_FRACTIONS: &[&str] = &["0", "0.25", "0.5", "0.75", "1", "1.5", "2"];
const SPEEDS: &[&str] = &["in roblox", "0.1", "0.2", "0.35", "0.5", "0.75", "1", "1.5", "2", "3", "4"];
const SPEED_VALUES: &[&str] = &["0.1", "0.2", "0.35", "0.5", "0.75", "1", "1.5", "2", "3", "4"];
const NUMBERS: &[&str] = &["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10"];

macro_rules! rows {
    ($($index:literal $key:literal $label:literal $help:literal $choices:expr, $kind:ident $names:expr, $values:expr;)*) => {
        const OPTIONS: &[Setting<InGame>] = &[$(choice($key, $label, $help, slot::<$index>, $choices)),*];
        const PROPERTIES: [Property; COUNT] = [$(Property { kind: $kind, names: $names, values: $values }),*];
    };
}

rows! {
    0 "quality" "graphics quality" "10 looks best and costs most" &["in roblox", "automatic", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10"], Token &["SavedQualityLevel"], NUMBERS;
    1 "optimize" "prefer" "what roblox favors when quality is set by hand" &["in roblox", "performance", "balanced", "quality"], Token &["GraphicsOptimizationMode"], &["0", "1", "2"];
    2 "stats" "performance stats" "roblox's own numbers at the top of the screen" TOGGLE, Bool &["PerformanceStatsVisible"], TOGGLE_VALUES;
    3 "volume" "volume" "master volume" PERCENT, Float &["MasterVolume"], FRACTIONS;
    4 "voice_volume" "voice chat volume" "how loud other players talk" VOICE_PERCENT, Float &["VoiceChatVolume"], VOICE_FRACTIONS;
    5 "party_volume" "party voice volume" "how loud your party talks" PERCENT, Float &["PartyVoiceVolume"], FRACTIONS;
    6 "camera" "camera mode" "how the camera moves" &["in roblox", "default", "classic", "follow", "orbital", "camera toggle"], Token &["ComputerCameraMovementMode"], &["0", "1", "2", "3", "4"];
    7 "custom_camera" "custom camera mode" "used by games with their own camera" &["in roblox", "default", "classic", "follow"], Token &["CameraMode"], &["0", "1", "2"];
    8 "movement" "movement mode" "how your character moves" &["in roblox", "default", "keyboard and mouse", "click to move"], Token &["ComputerMovementMode"], &["0", "1", "2"];
    9 "shift_lock" "shift lock switch" "let shift lock the mouse to the camera" TOGGLE, Token &["ControlMode"], &["1", "0"];
    10 "invert_camera" "invert camera" "flip up and down" TOGGLE, Bool &["CameraYInverted"], TOGGLE_VALUES;
    11 "sensitivity" "camera sensitivity" "how fast the mouse turns the camera" SPEEDS, Float &["MouseSensitivity"], SPEED_VALUES;
    12 "first_person" "first person sensitivity" "mouse speed in first person" SPEEDS, Vector &["MouseSensitivityFirstPerson"], SPEED_VALUES;
    13 "third_person" "third person sensitivity" "mouse speed in third person" SPEEDS, Vector &["MouseSensitivityThirdPerson"], SPEED_VALUES;
    14 "gamepad" "gamepad sensitivity" "how fast a gamepad turns the camera" SPEEDS, Float &["GamepadCameraSensitivity"], SPEED_VALUES;
    15 "gamepad_vibration" "gamepad vibration" "how strongly a gamepad shakes" PERCENT, Float &["HapticStrength"], FRACTIONS;
    16 "chat" "chat" "show the chat window" TOGGLE, Bool &["ChatVisible"], TOGGLE_VALUES;
    17 "player_list" "player list" "show who is in the server" TOGGLE, Bool &["PlayerListVisible"], TOGGLE_VALUES;
    18 "player_names" "player names" "show names above players" TOGGLE, Bool &["PlayerNamesEnabled"], TOGGLE_VALUES;
    19 "badges" "badge notices" "show a notice when you earn a badge" TOGGLE, Bool &["BadgeVisible"], TOGGLE_VALUES;
    20 "people_page" "people page" "layout of the people page" &["in roblox", "cards", "list"], Token &["PeoplePageLayout"], &["0", "1"];
    21 "translate_chat" "translate chat" "translate messages into your language" TOGGLE, Bool &["ChatTranslationEnabled"], TOGGLE_VALUES;
    22 "translate_switch" "translation switch" "show the switch for translated chat" TOGGLE, Bool &["ChatTranslationToggleEnabled"], TOGGLE_VALUES;
    23 "menu_keys" "menu navigation key" "move through menus with the keyboard" TOGGLE, Bool &["UiNavigationKeyBindEnabled"], TOGGLE_VALUES;
    24 "skip_tutorials" "skip tutorials" "hide roblox's own tutorials" TOGGLE, Bool &["AllTutorialsDisabled"], TOGGLE_VALUES;
    25 "text_size" "text size" "size of text in roblox's menus" &["in roblox", "medium", "large", "larger", "largest"], Token &["PreferredTextSize"], &["1", "2", "3", "4"];
    26 "transparency" "menu transparency" "how see-through roblox's menus are" PERCENT, Float &["PreferredTransparency"], FRACTIONS;
    27 "reduced_motion" "reduce motion" "fewer moving effects in menus" TOGGLE, Bool &["ReducedMotion"], TOGGLE_VALUES;
    28 "read_aloud" "read aloud" "let roblox read text to you" TOGGLE, Bool &["ReadAloud"], TOGGLE_VALUES;
    29 "vr_comfort" "vr comfort" "how gentle movement is in vr" &["in roblox", "comfort", "normal", "expert", "custom"], Token &["VRComfortSetting"], &["0", "1", "2", "3"];
    30 "vr_vignette" "vr vignette" "darken the edges while moving in vr" TOGGLE, Bool &["VignetteEnabled"], TOGGLE_VALUES;
    31 "vr_smooth_turning" "vr smooth turning" "turn smoothly instead of in steps" TOGGLE, Bool &["VRSmoothRotationEnabled"], TOGGLE_VALUES;
    32 "vr_follow_camera" "vr follow camera" "follow your character in third person" TOGGLE, Bool &["VRThirdPersonFollowCamEnabled"], TOGGLE_VALUES;
    33 "vr_custom_vignette" "custom vr vignette" "vignette when vr comfort is custom" TOGGLE, Bool &["VignetteEnabledCustomOption"], TOGGLE_VALUES;
    34 "vr_custom_turning" "custom vr smooth turning" "smooth turning when vr comfort is custom" TOGGLE, Bool &["VRSmoothRotationEnabledCustomOption"], TOGGLE_VALUES;
    35 "vr_custom_camera" "custom vr follow camera" "follow camera when vr comfort is custom" TOGGLE, Bool &["VRThirdPersonFollowCamEnabledCustomOption"], TOGGLE_VALUES;
    36 "profiler" "on-screen profiler" "roblox's microprofiler, for developers" TOGGLE, Bool &["OnScreenProfilerEnabled"], TOGGLE_VALUES;
    37 "profiler_server" "profiler web server" "open the microprofiler from a browser" TOGGLE, Bool &["MicroProfilerWebServerEnabled"], TOGGLE_VALUES;
}

impl InGame {
    pub(super) fn options() -> &'static [Setting<Self>] {
        OPTIONS
    }

    pub(super) fn load(stored: &Value) -> Self {
        let mut settings = Self::default();
        for option in OPTIONS {
            option.load(&mut settings, stored);
        }
        settings
    }

    pub(super) fn save(self) -> Value {
        let mut stored = Map::new();
        for option in OPTIONS {
            option.save(self, &mut stored);
        }
        Value::Object(stored)
    }

    pub fn chosen(self) -> impl Iterator<Item = (Kind, &'static str, &'static str)> {
        PROPERTIES.iter().zip(self.0).filter_map(|(property, choice)| Some((property, *property.values.get(choice.checked_sub(1)?)?))).flat_map(|(property, value)| property.names.iter().map(move |name| (property.kind, *name, value)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::field::Field;
    use super::*;

    #[test]
    fn every_choice_has_its_own_property_and_value() {
        assert_eq!(InGame::default().chosen().count(), 0);
        for (index, (option, property)) in OPTIONS.iter().zip(&PROPERTIES).enumerate() {
            let Field::Choice(_, choices) = option.field else { panic!("{} is not a choice", option.key) };
            assert_eq!(choices.len(), property.values.len() + 1, "{}", option.key);
            let mut settings = InGame::default();
            option.change(&mut settings, false);
            assert_eq!(settings.0[index], 1, "{}", option.key);
            let chosen: Vec<_> = settings.chosen().collect();
            assert_eq!(chosen.len(), property.names.len());
            assert_eq!(chosen[0].2, property.values[0]);
            assert!(InGame::load(&settings.save()) == settings);
        }
    }
}
