//! Tells when the interface is overloaded badly enough to hear.

/// A hard pick stroke touches the converter's ceiling for a moment without anyone hearing it. This waits until the input has
/// spent a good part of a tenth of a second there, stays on for a while so that it can be seen, then goes out by itself.
pub struct Overload {
    /// Samples in ten milliseconds.
    step: u32,
    n: u32,
    at_top: u32,
    last: [u32; 10],
    k: usize,
    hold: u32,
}

/// How much of the last tenth of a second has to be at the ceiling.
const SHARE: f32 = 0.05;
/// How long the light stays on after that, in steps of ten milliseconds.
const HOLD: u32 = 150;

impl Overload {
    pub fn new(fs: f64) -> Overload {
        Overload { step: ((fs / 100.0) as u32).max(1), n: 0, at_top: 0, last: [0; 10], k: 0, hold: 0 }
    }

    /// Takes one sample; true when an overload begins.
    #[inline]
    pub fn push(&mut self, x: f32) -> bool {
        self.at_top += (x.abs() >= 0.9999) as u32;
        self.n += 1;
        if self.n < self.step {
            return false;
        }
        self.last[self.k] = self.at_top;
        self.k = (self.k + 1) % self.last.len();
        (self.n, self.at_top) = (0, 0);
        let was = self.lit();
        if self.last.iter().sum::<u32>() as f32 >= SHARE * (self.step * self.last.len() as u32) as f32 {
            self.hold = HOLD;
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
        self.lit() && !was
    }

    pub fn lit(&self) -> bool {
        self.hold > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (how often it came on, how long it was on) for `top` samples at the ceiling out of every `every`, for `secs`, then quiet.
    fn run(top: usize, every: usize, secs: f64) -> (u32, f64) {
        let mut o = Overload::new(48000.0);
        let (mut times, mut on) = (0, 0);
        for i in 0..(48000.0 * (secs + 3.0)) as usize {
            let x = if (i as f64) < 48000.0 * secs && i % every < top { 1.0 } else { 0.3 };
            times += o.push(x) as u32;
            on += o.lit() as u32;
        }
        (times, on as f64 / 48000.0)
    }

    #[test]
    fn a_pick_stroke_is_not_an_overload() {
        // 30 samples at the ceiling in one go, three times a second
        assert_eq!(run(30, 16000, 5.0), (0, 0.0));
    }

    #[test]
    fn a_real_overload_lights_it_and_it_goes_out() {
        let (times, on) = run(20, 100, 0.5);
        assert_eq!(times, 1);
        assert!((1.5..2.3).contains(&on), "{on}");
    }
}
