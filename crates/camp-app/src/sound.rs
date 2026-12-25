//! CAMP's own alert sounds, made by scripts/make-sounds.py and free to reuse.

pub struct Sound {
    pub id: &'static str,
    pub name: &'static str,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    wav: &'static [u8],
}

macro_rules! sounds {
    ($($id:literal $name:literal),* $(,)?) => {
        &[$(Sound {
            id: $id,
            name: $name,
            wav: include_bytes!(concat!("../../../assets/sounds/", $id, ".wav")),
        }),*]
    };
}

pub const ALL: &[Sound] = sounds![
    "dusk" "Dusk",
    "knock" "Knock",
    "gong" "Gong",
    "nudge" "Nudge",
    "doorbell" "Doorbell",
    "alert" "Alert",
    "sunrise" "Sunrise",
    "chime" "Chime",
    "sparkle" "Sparkle",
];

pub fn find(id: &str) -> Option<&'static Sound> {
    ALL.iter().find(|s| s.id == id)
}

/// The next choice in either direction; `none` sits between the two ends.
pub fn step(id: &str, by: i32) -> &'static str {
    let count = ALL.len() as i32 + 1;
    let at = ALL
        .iter()
        .position(|s| s.id == id)
        .map_or(0, |i| i as i32 + 1);
    match (at + by).rem_euclid(count) {
        0 => "none",
        i => ALL[i as usize - 1].id,
    }
}

impl Sound {
    #[cfg(target_os = "macos")]
    pub fn play(&'static self) {
        use objc2::AnyThread;
        use objc2_app_kit::NSSound;
        use objc2_foundation::NSData;
        thread_local! {
            // A sound stops when it is released, and a new one cuts it short.
            static LAST: std::cell::RefCell<Option<objc2::rc::Retained<NSSound>>> =
                const { std::cell::RefCell::new(None) };
        }
        let sound = NSSound::initWithData(NSSound::alloc(), &NSData::with_bytes(self.wav));
        LAST.with_borrow_mut(|last| {
            if let Some(last) = last.take() {
                last.stop();
            }
            if let Some(sound) = &sound {
                sound.play();
            }
            *last = sound;
        });
    }

    #[cfg(windows)]
    pub fn play(&'static self) {
        use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
        // SAFETY: the bytes are a complete WAV file that lives forever.
        unsafe {
            PlaySoundW(
                self.wav.as_ptr().cast(),
                std::ptr::null_mut(),
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }

    /// Whichever sound server this desktop has, its own player knows it.
    #[cfg(target_os = "linux")]
    pub fn play(&'static self) {
        std::thread::spawn(|| {
            let Ok(store) = camp_core::store::Store::open_default() else {
                return;
            };
            let dir = store.path("sounds");
            let file = dir.join(format!("{}.wav", self.id));
            if std::fs::read(&file).ok().as_deref() != Some(self.wav)
                && std::fs::create_dir_all(&dir)
                    .and_then(|()| std::fs::write(&file, self.wav))
                    .is_err()
            {
                return;
            }
            for player in ["pw-play", "paplay", "aplay"] {
                let played = std::process::Command::new(player)
                    .arg(&file)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                if played.is_ok_and(|s| s.success()) {
                    return;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_go_round_through_silence() {
        assert_eq!(step("none", 1), "dusk");
        assert_eq!(step("dusk", -1), "none");
        assert_eq!(step("sparkle", 1), "none");
        assert_eq!(step("none", -1), "sparkle");
        assert!(ALL.iter().all(|s| s.wav.starts_with(b"RIFF")));
    }
}
