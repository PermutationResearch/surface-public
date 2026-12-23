mod common;

use common::Folder;
use regex::Regex;
use std::{fs, process::Command};
use surface_agent::voice::{check, Voice};

fn voice(folder: &Folder, language: &str) -> Option<Voice> {
    Voice::new(&folder.0, language).expect("the folder can be written to")
}

#[test]
fn only_a_wav_file_is_taken() {
    let folder = Folder::new();
    let sound = [0; 100];
    let refused = match voice(&folder, "en-US") {
        Some(voice) => voice.write_down(&sound).map(drop),
        None => check(&sound),
    };
    assert_eq!(refused.expect_err("that is no WAV file").status, Some(400));
}

#[test]
fn mac_os_writes_down_what_is_said_and_nothing_for_silence() {
    if !cfg!(target_os = "macos") {
        return eprintln!("skipped: needs macOS");
    }
    let folder = Folder::new();
    let english = voice(&folder, "en-US");
    let ready = Command::new(folder.0.join("voice"))
        .arg("list")
        .output()
        .ok();
    let ready = ready.filter(|done| done.status.success());
    let listed = ready.is_some_and(|done| {
        let languages = String::from_utf8_lossy(&done.stdout);
        languages.lines().any(|line| line == "en-US")
    });
    let Some(english) = english.filter(|_| listed) else {
        return eprintln!("skipped: needs macOS 26 with its English speech model");
    };
    let file = folder.0.join("said.wav");
    let say = |text: &str| {
        let said = Command::new("say")
            .args(["-v", "Samantha", "-o"])
            .arg(&file)
            .args(["--data-format=LEI16@16000", text])
            .status();
        assert!(said.expect("say runs").success(), "say failed");
        english.write_down(&fs::read(&file).expect("the sound"))
    };
    let heard = say("Open the settings and turn on dark mode.").expect("it writes it down");
    let wanted = Regex::new("(?i)open the settings and turn on dark mode").expect("a pattern");
    assert!(wanted.is_match(&heard), "{heard}");
    assert_eq!(say("[[slnc 1500]]").expect("it writes it down"), "");
    let other = voice(&folder, "xx-XX").expect("built with speech");
    let sound = fs::read(&file).expect("the sound");
    let refused = other.write_down(&sound).expect_err("no such language");
    assert_eq!(refused.status, Some(501));
}
