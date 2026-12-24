// The notifications of the volume, brightness and media binds, with
// stand-ins for the programs they run: What each is asked, and what the bar
// says of its answer.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use demiurge_core::notify::{brightness_delta, media_command, toggle_mute, volume_delta};

// Any of the three programs, by the name it is started under: It logs what
// it is asked and answers what the file `told` has for that, and with
// nothing there it fails, as they do without a sink, a backlight or a
// player.
const STAND_IN: &str = r#"#!/usr/bin/python3 -IS
import json, sys
name, asked = sys.argv[0].rpartition("/")[2], sys.argv[1:]
with open("calls", "a") as calls:
    calls.write(" ".join([name, *asked[:1 if asked[0] == "metadata" else None]]) + "\n")
with open("told") as told:
    answer = json.load(told).get(f"{name} {asked[0]}")
if answer is None:
    sys.exit(1)
if asked[0] == "metadata":
    answer = asked[2].replace("{{title}}", answer[0]).replace("{{artist}}", answer[1])
print(answer)
"#;

// PATH is the whole process's, so the test runs itself again as a child with
// one that holds the stand-ins alone.
#[test]
fn a_bind_runs_its_program_and_says_what_it_reads_back() {
    const CHILD: &str = "DEMIURGE_NOTIFY_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return said_of_each_answer();
    }
    let dir = std::env::temp_dir().join(format!("demiurge-notify-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for name in ["wpctl", "brightnessctl", "playerctl"] {
        fs::write(dir.join(name), STAND_IN).unwrap();
        fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_bind_runs_its_program_and_says_what_it_reads_back", "--nocapture"])
        .env(CHILD, "1")
        .env("PATH", &dir)
        .current_dir(&dir)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(dir);
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&child.stderr));
}

fn said_of_each_answer() {
    type Row = (&'static str, fn() -> String, &'static str, &'static [&'static str]);
    let table: [Row; 10] = [
        (
            r#"{"wpctl get-volume": "Volume: 0.55"}"#,
            || volume_delta("5%+"),
            "System Volume, 55%.",
            &["wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+", "wpctl get-volume @DEFAULT_AUDIO_SINK@"],
        ),
        (
            "{}",
            || volume_delta("5%-"),
            "System Volume, unknown.",
            &["wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-", "wpctl get-volume @DEFAULT_AUDIO_SINK@"],
        ),
        (
            r#"{"wpctl get-volume": "Volume: 0.50 [MUTED]"}"#,
            || toggle_mute(false),
            "System Volume, MUTED.",
            &["wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle", "wpctl get-volume @DEFAULT_AUDIO_SINK@"],
        ),
        (
            r#"{"wpctl get-volume": "Volume: 1.00"}"#,
            || toggle_mute(true),
            "Microphone, 100%.",
            &["wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle", "wpctl get-volume @DEFAULT_AUDIO_SOURCE@"],
        ),
        (
            r#"{"brightnessctl -m": "intel_backlight,backlight,600,60%,1000"}"#,
            || brightness_delta("5%+"),
            "Brightness, 60%.",
            &["brightnessctl set 5%+", "brightnessctl -m"],
        ),
        ("{}", || brightness_delta("5%-"), "Brightness, unknown.", &["brightnessctl set 5%-", "brightnessctl -m"]),
        (
            r#"{"playerctl status": "Playing", "playerctl metadata": ["Blue", "Joni Mitchell"]}"#,
            || media_command("play-pause"),
            "Playing, Blue — Joni Mitchell.",
            &["playerctl play-pause", "playerctl status", "playerctl metadata"],
        ),
        // A player that names no artist, one that names nothing, and none.
        (
            r#"{"playerctl status": "Paused", "playerctl metadata": ["Blue", ""]}"#,
            || media_command("next"),
            "Paused, Blue.",
            &["playerctl next", "playerctl status", "playerctl metadata"],
        ),
        (
            r#"{"playerctl status": "Stopped", "playerctl metadata": ["", ""]}"#,
            || media_command("previous"),
            "Stopped.",
            &["playerctl previous", "playerctl status", "playerctl metadata"],
        ),
        ("{}", || media_command("next"), "No media player.", &["playerctl next", "playerctl status"]),
    ];
    for (told, bind, said, asked) in table {
        fs::write("told", told).unwrap();
        fs::write("calls", "").unwrap();
        assert_eq!(bind(), format!("NOTIFICATION: {said}"), "{told}");
        assert_eq!(fs::read_to_string("calls").unwrap().lines().collect::<Vec<_>>(), asked, "{told}");
    }
}
