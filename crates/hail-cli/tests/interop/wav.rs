use std::f64::consts::PI;
use std::path::Path;

const RATE: u32 = 8_000;
const LOUD: u16 = 2_000;

pub fn write_tone(path: &Path, hz: f64) {
    let samples = RATE * 120;
    let data_len = samples * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for n in 0..samples {
        let phase = 2.0 * PI * hz * f64::from(n) / f64::from(RATE);
        wav.extend_from_slice(&((phase.sin() * 8_000.0) as i16).to_le_bytes());
    }
    std::fs::write(path, wav).expect("write the tone");
}

pub struct Audio {
    rate: f64,
    samples: Vec<i16>,
}

impl Audio {
    pub fn read(path: &Path) -> Option<Audio> {
        let wav = std::fs::read(path).ok()?;
        let at = wav.windows(4).position(|window| window == b"data")? + 8;
        let channels = usize::from(u16::from_le_bytes(wav.get(22..24)?.try_into().ok()?)).max(1);
        let rate = u32::from_le_bytes(wav.get(24..28)?.try_into().ok()?);
        let (pairs, _) = wav.get(at..)?.as_chunks::<2>();
        Some(Audio {
            rate: f64::from(rate.max(1)),
            samples: pairs
                .iter()
                .step_by(channels)
                .map(|pair| i16::from_le_bytes(*pair))
                .collect(),
        })
    }

    pub fn after(self, skip: usize) -> Audio {
        Audio {
            rate: self.rate,
            samples: self.samples.get(skip..).unwrap_or_default().to_vec(),
        }
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn loud(&self) -> usize {
        self.samples
            .iter()
            .filter(|sample| sample.unsigned_abs() > LOUD)
            .count()
    }

    pub fn loud_seconds(&self) -> f64 {
        self.loud() as f64 / self.rate
    }

    pub fn share_of(&self, hz: f64) -> f64 {
        let Some(first) = self
            .samples
            .iter()
            .position(|sample| sample.unsigned_abs() > LOUD)
        else {
            return 0.0;
        };
        let window = &self.samples[first..];
        let omega = 2.0 * PI * hz / self.rate;
        let coefficient = 2.0 * omega.cos();
        let (mut previous, mut before) = (0.0f64, 0.0f64);
        let mut energy = 0.0f64;
        for sample in window {
            let value = f64::from(*sample);
            let next = value + coefficient * previous - before;
            before = previous;
            previous = next;
            energy += value * value;
        }
        if energy == 0.0 {
            return 0.0;
        }
        let power = previous * previous + before * before - coefficient * previous * before;
        2.0 * power / (window.len() as f64 * energy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_tone_is_found_at_its_own_frequency_only() {
        let dir = std::env::temp_dir().join(format!("hail-interop-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.wav");
        write_tone(&path, 1000.0);
        let audio = Audio::read(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(audio.share_of(1000.0) > 0.8);
        assert!(audio.share_of(440.0) < 0.1);
        assert!(audio.loud() > 100_000);
        assert!(audio.loud_seconds() > 10.0);
    }

    #[test]
    fn nothing_new_after_the_end_is_empty_not_everything() {
        let dir = std::env::temp_dir().join(format!("hail-interop-after-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("tone.wav");
        write_tone(&path, 1000.0);
        let audio = Audio::read(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let length = audio.len();
        let beyond = audio.after(length + 1);
        assert_eq!(beyond.len(), 0);
        assert_eq!(beyond.share_of(1000.0), 0.0);
    }
}
