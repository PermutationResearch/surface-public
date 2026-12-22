//! Slim mode: switch off the Google apps a test phone does not need, so the app
//! under test has more memory, and switch on again exactly those.
//!
//! What was switched off is written on the phone itself before anything changes,
//! so undo works after a crash and from another computer. Apps that an installed
//! app says it talks to stay on, and one that somebody opens comes back.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::{lock, Phone, QUICK};

const RECORD: &str = "surface_slim";
/// Android takes a while over two dozen apps on a busy computer.
const LIMIT: Duration = Duration::from_secs(90);
/// How often the phone is asked whether another program changed slim mode.
const ASK_AGAIN: Duration = Duration::from_secs(30);

struct Group {
    id: &'static str,
    name: &'static str,
    packages: &'static [&'static str],
}

/// Not here, as apps break without them: Play services and store, the browser,
/// the dialer, the keyboard and the home screen.
const GROUPS: &[Group] = &[
    Group {
        id: "assistant",
        name: "Search and assistant",
        packages: &[
            "com.google.android.googlequicksearchbox",
            "com.google.android.as",
            "com.google.android.as.oss",
            "com.google.android.settings.intelligence",
            "com.google.android.odad",
            "com.google.android.federatedcompute",
            "com.google.android.ondevicepersonalization.services",
        ],
    },
    Group {
        id: "media",
        name: "YouTube, Music and Photos",
        packages: &[
            "com.google.android.youtube",
            "com.google.android.apps.youtube.music",
            "com.google.android.apps.photos",
        ],
    },
    Group {
        id: "office",
        name: "Gmail, Drive and Calendar",
        packages: &[
            "com.google.android.gm",
            "com.google.android.apps.docs",
            "com.google.android.calendar",
        ],
    },
    Group {
        id: "maps",
        name: "Maps",
        packages: &["com.google.android.apps.maps"],
    },
    Group {
        id: "messages",
        name: "Messages and Contacts",
        packages: &[
            "com.google.android.apps.messaging",
            "com.google.android.contacts",
        ],
    },
    Group {
        id: "speech",
        name: "Speech and screen reader",
        packages: &[
            "com.google.android.tts",
            "com.google.android.marvin.talkback",
        ],
    },
    Group {
        id: "extras",
        name: "Printing, car, health and ads",
        packages: &[
            "com.google.android.projection.gearhead",
            "com.google.android.printservice.recommendation",
            "com.android.bips",
            "com.android.printspooler",
            "com.google.android.feedback",
            "com.google.android.adservices.api",
            "com.google.android.healthconnect.controller",
            "com.google.android.apps.wellbeing",
        ],
    },
];

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Slim {
    /// What Surface switched off.
    off: Vec<String>,
    /// Of those, what something else switched on again.
    back: Vec<String>,
    /// The phone's own clock, up to which its log was read for apps to wake.
    read_to: String,
    /// When the phone was asked, as another program can change it.
    asked: Option<Instant>,
}

impl Slim {
    pub(crate) fn json(&self) -> Value {
        let groups: Vec<Value> = GROUPS
            .iter()
            .map(|group| {
                let off = group
                    .packages
                    .iter()
                    .filter(|package| self.off.iter().any(|off| off == *package))
                    .count();
                json!({"id": group.id, "name": group.name, "off": off})
            })
            .collect();
        json!({"on": !self.off.is_empty(), "off": self.off, "back_on": self.back, "groups": groups})
    }
}

/// Only names Surface knows, as the record comes from the phone and goes back
/// into a command.
fn known(text: &str) -> Vec<String> {
    let text: BTreeSet<&str> = text.trim().split(',').map(str::trim).collect();
    all()
        .filter(|package| text.contains(package))
        .map(String::from)
        .collect()
}

fn all() -> impl Iterator<Item = &'static str> {
    GROUPS
        .iter()
        .flat_map(|group| group.packages.iter().copied())
}

/// The names in `package:org.chat` lines.
fn listed(out: &str) -> BTreeSet<&str> {
    out.lines()
        .filter_map(|line| line.trim().strip_prefix("package:"))
        .collect()
}

/// Every package a piece of the phone's own report mentions.
fn mentions<'a>(out: &'a str, package: &str) -> Option<&'a str> {
    let inside = |ch: char| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_';
    out.match_indices(package).find_map(|(at, name)| {
        let before = out[..at].chars().next_back();
        let after = out[at + name.len()..].chars().next();
        (!before.is_some_and(inside) && !after.is_some_and(inside)).then_some(name)
    })
}

impl Phone {
    fn ask_slim(&self) -> Result<Slim, String> {
        let out = self.shell(&format!(
            "settings get global {RECORD}; date +'%m-%d %H:%M:%S.000'; pm list packages -d --user 0"
        ))?;
        let mut lines = out.lines();
        let off = known(lines.next().unwrap_or(""));
        let read_to = lines.next().unwrap_or("").trim().to_string();
        let disabled = listed(&out);
        Ok(Slim {
            back: off
                .iter()
                .filter(|package| !disabled.contains(package.as_str()))
                .cloned()
                .collect(),
            off,
            read_to,
            asked: Some(Instant::now()),
        })
    }

    /// What slim mode has switched off, asked of the phone.
    pub fn slim_status(&self) -> Result<Value, String> {
        self.check_on()?;
        self.android_only()?;
        let slim = self.ask_slim()?;
        let out = slim.json();
        *lock(&self.slim) = slim;
        Ok(out)
    }

    /// Add names to the record on the phone and take others out, in one go: another
    /// program that uses slim mode may have changed it since it was read.
    fn edit_record(&self, add: &[String], remove: &[String]) -> Result<(), String> {
        if add.is_empty() && remove.is_empty() {
            return Ok(());
        }
        let (add, remove) = (add.join(" "), remove.join(" "));
        self.shell(&format!(
            "r=$(settings get global {RECORD}); [ \"$r\" = null ] && r=; n=; \
             for p in $(echo \"$r\" | tr , ' ') {add}; do \
             case \" {remove} \" in *\" $p \"*) continue;; esac; \
             case \",$n,\" in *\",$p,\"*) ;; *) n=\"${{n:+$n,}}$p\";; esac; done; \
             if [ -n \"$n\" ]; then settings put global {RECORD} \"$n\"; \
             else settings delete global {RECORD}; fi"
        ))
        .map(|_| ())
    }

    /// Switch these on again and forget those that are. Returns what slim mode is
    /// now: what Android kept off is still in it.
    fn switch_on(&self, packages: &[String]) -> Result<Slim, String> {
        self.switch("enable", packages)?;
        let mut slim = self.ask_slim()?;
        let on = |package: &String| packages.contains(package) && slim.back.contains(package);
        let on: Vec<String> = slim.off.iter().filter(|p| on(p)).cloned().collect();
        self.edit_record(&[], &on)?;
        slim.off.retain(|package| !on.contains(package));
        slim.back.retain(|package| !on.contains(package));
        Ok(slim)
    }

    /// `keep` holds the ids of groups, or packages, that stay on. With `restart`
    /// the phone restarts, which is when the computer gets the memory back.
    pub fn slim(&self, value: &Value) -> Result<Value, String> {
        let keep: Vec<String> = value
            .get("keep")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
        for name in &keep {
            if !GROUPS.iter().any(|group| group.id == name) && !all().any(|known| known == name) {
                let ids: Vec<_> = GROUPS.iter().map(|group| group.id).collect();
                return Err(format!("cannot keep {name}: use {}", ids.join(", ")));
            }
        }
        {
            let _turn = lock(&self.turn);
            self.check_ready()?;
            self.android_only()?;
            let before = self.ask_slim()?;
            let enabled = self.shell("pm list packages -e --user 0")?;
            let enabled = listed(&enabled);
            // What the installed apps say they talk to, and what Android itself is
            // set to use for typing and reading the screen aloud.
            let needs = self.adb.shell(
                &self.serial,
                "for p in $(pm list packages -3 --user 0 | cut -d: -f2); do dumpsys package $p | grep queriesPackages=; done; settings get secure default_input_method; settings get secure enabled_accessibility_services",
                LIMIT,
            )?;
            let front = lock(&self.state).app.clone();
            let off: Vec<String> = GROUPS
                .iter()
                .filter(|group| !keep.iter().any(|name| name == group.id))
                .flat_map(|group| group.packages.iter().copied())
                .filter(|package| enabled.contains(package))
                .filter(|package| !keep.iter().any(|name| name == package))
                .filter(|package| mentions(&needs, package).is_none() && front != *package)
                .map(String::from)
                .collect();
            // Kept this time, though switched off the time before.
            let kept = |package: &String| {
                let group = |group: &&Group| group.packages.contains(&package.as_str());
                keep.contains(package)
                    || GROUPS
                        .iter()
                        .filter(group)
                        .any(|group| keep.iter().any(|name| name == group.id))
            };
            let wake: Vec<String> = before.off.into_iter().filter(kept).collect();
            let left = self.switch_on(&wake)?;
            if off.is_empty() && left.off.is_empty() {
                return Err("there is nothing to switch off on this phone".into());
            }
            self.edit_record(&off, &[])?;
            self.switch("disable-user", &off)?;
            let mut after = self.ask_slim()?;
            // Whatever Android would not switch off is not ours to switch on.
            let refused = |package: &&String| after.back.contains(package) && off.contains(package);
            let refused: Vec<String> = after.off.iter().filter(refused).cloned().collect();
            if !refused.is_empty() {
                self.edit_record(&[], &refused)?;
                after = self.ask_slim()?;
            }
            self.record(
                "Slim mode on",
                true,
                &format!("{} apps switched off", after.off.len() - after.back.len()),
            );
            *lock(&self.slim) = after;
        }
        if value.get("restart").and_then(Value::as_bool) == Some(true) {
            self.cycle(false)?;
        }
        Ok(lock(&self.slim).json())
    }

    /// Switch on again what slim mode switched off, and nothing else.
    pub fn unslim(&self) -> Result<Value, String> {
        let _turn = lock(&self.turn);
        self.check_ready()?;
        self.android_only()?;
        let before = self.ask_slim()?;
        if !before.off.is_empty() {
            let after = self.switch_on(&before.off)?;
            let still = after.off.iter().filter(|off| before.off.contains(off));
            let still = still.count();
            if still > 0 {
                *lock(&self.slim) = after;
                return Err(format!(
                    "{still} apps did not switch on again. Try once more"
                ));
            }
            self.record(
                "Slim mode off",
                true,
                &format!("{} apps switched on again", before.off.len()),
            );
        }
        let slim = self.ask_slim()?;
        let out = slim.json();
        *lock(&self.slim) = slim;
        Ok(out)
    }

    fn switch(&self, how: &str, packages: &[String]) -> Result<(), String> {
        if packages.is_empty() {
            return Ok(());
        }
        // One app that Android refuses must not stop the others.
        let line = format!(
            "for p in {}; do pm {how} --user 0 $p; done 2>&1; true",
            packages.join(" ")
        );
        self.adb.shell(&self.serial, &line, LIMIT).map(|_| ())
    }

    /// Wake an app that was switched off, because an agent opens it.
    pub(crate) fn wake(&self, package: &str) -> Result<(), String> {
        if !all().any(|known| known == package) {
            return Ok(());
        }
        let mut slim = self.ask_slim()?;
        let listed = slim.off.iter().any(|off| off == package);
        let was_off = listed && !slim.back.iter().any(|back| back == package);
        if listed {
            slim = self.switch_on(&[package.to_string()])?;
        }
        let still = slim.off.iter().any(|off| off == package);
        self.keep_slim(slim);
        let name = crate::app_name(package);
        if still {
            return Err(format!("Android did not switch {name} on again"));
        }
        if was_off {
            let doing = format!("Switched {name} on again");
            self.record(&doing, true, "it was opened");
        }
        Ok(())
    }

    /// Remember what the phone said, but not that its log was read up to now.
    fn keep_slim(&self, mut slim: Slim) {
        let mut held = lock(&self.slim);
        if !held.off.is_empty() {
            slim.read_to = std::mem::take(&mut held.read_to);
        }
        *held = slim;
    }

    /// Wake what an app on the phone tried to open since the last look.
    pub(crate) fn wake_wanted(&self) {
        let recent = |at: Instant| at.elapsed() < ASK_AGAIN;
        if !lock(&self.slim).asked.is_some_and(recent) {
            if let Ok(slim) = self.ask_slim() {
                self.keep_slim(slim);
            }
        }
        let slim = lock(&self.slim).clone();
        if slim.off.is_empty() || slim.read_to.is_empty() {
            return;
        }
        let out = self.adb.shell(
            &self.serial,
            &format!(
                "date +'%m-%d %H:%M:%S.000'; logcat -d -t '{}' -s ActivityTaskManager:I | grep ' START '; true",
                slim.read_to
            ),
            QUICK,
        );
        let Ok(out) = out else { return };
        if let Some(now) = out.lines().next().filter(|line| line.contains(':')) {
            lock(&self.slim).read_to = now.trim().into();
        }
        for package in wanted(&out, &slim.off) {
            let _ = self.wake(&package);
        }
    }
}

/// Packages that were asked for by name and are off.
fn wanted(out: &str, off: &[String]) -> Vec<String> {
    let asked: BTreeSet<&str> = out
        .lines()
        .filter(|line| line.contains(" START "))
        .flat_map(|line| line.split([' ', '{', '}']))
        .filter_map(|word| {
            word.strip_prefix("pkg=")
                .or_else(|| word.strip_prefix("cmp="))
        })
        .map(|name| name.split('/').next().unwrap_or(name))
        .collect();
    off.iter()
        .filter(|package| asked.contains(package.as_str()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_only_holds_apps_surface_knows() {
        let off = known("com.google.android.gm,x; reboot,com.google.android.youtube\n");
        assert_eq!(off, ["com.google.android.youtube", "com.google.android.gm"]);
        assert!(known("null").is_empty());
        let every: BTreeSet<_> = all().collect();
        assert_eq!(every.len(), all().count(), "no app is in two groups");
    }

    #[test]
    fn an_app_another_one_needs_is_found_by_its_whole_name() {
        let needs = "queriesPackages=[com.google.android.apps.maps, com.google.android.gms.x]";
        assert!(mentions(needs, "com.google.android.apps.maps").is_some());
        assert!(
            mentions(needs, "com.google.android.gm").is_none(),
            "gms is not gm"
        );
    }

    #[test]
    fn only_an_app_that_is_opened_by_name_is_woken() {
        let off = known("com.google.android.youtube,com.google.android.apps.maps");
        let log = "12-16 13:00:00.000  600 900 I ActivityTaskManager: START u0 {act=android.intent.action.VIEW dat=geo:0,0 pkg=com.google.android.apps.maps} with LAUNCH_MULTIPLE from uid 10186\n12-16 13:00:01.000 600 900 I ActivityTaskManager: Displayed com.google.android.youtube/.Home\n";
        assert_eq!(wanted(log, &off), ["com.google.android.apps.maps"]);
    }
}
