//! Saída de áudio (WASAPI via cpal) com reamostragem e controle dinâmico de
//! taxa (DRC): ajusta levemente a taxa conforme o buffer enche/esvazia, para
//! nunca estalar nem acumular atraso. O modo mudo (testes) descarta tudo.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

/// Fila circular SPSC de amostras estéreo intercaladas (f32).
struct Ring {
    buf: Box<[std::cell::UnsafeCell<f32>]>,
    cap: usize,
    head: AtomicUsize, // escrita
    tail: AtomicUsize, // leitura
}
unsafe impl Sync for Ring {}
unsafe impl Send for Ring {}

impl Ring {
    fn new(cap: usize) -> Ring {
        let buf = (0..cap).map(|_| std::cell::UnsafeCell::new(0.0)).collect::<Vec<_>>().into_boxed_slice();
        Ring { buf, cap, head: AtomicUsize::new(0), tail: AtomicUsize::new(0) }
    }
    fn len(&self) -> usize {
        let h = self.head.load(Ordering::Acquire);
        let t = self.tail.load(Ordering::Acquire);
        (h + self.cap - t) % self.cap
    }
    fn free(&self) -> usize {
        self.cap - 1 - self.len()
    }
    fn push(&self, s: f32) -> bool {
        let h = self.head.load(Ordering::Relaxed);
        let n = (h + 1) % self.cap;
        if n == self.tail.load(Ordering::Acquire) {
            return false;
        }
        unsafe { *self.buf[h].get() = s };
        self.head.store(n, Ordering::Release);
        true
    }
    fn pop(&self) -> Option<f32> {
        let t = self.tail.load(Ordering::Relaxed);
        if t == self.head.load(Ordering::Acquire) {
            return None;
        }
        let v = unsafe { *self.buf[t].get() };
        self.tail.store((t + 1) % self.cap, Ordering::Release);
        Some(v)
    }
}

struct Shared {
    ring: Ring,
    volume: AtomicU32, // f32 bits
    muted: AtomicBool,
    underruns: AtomicUsize,
}

pub struct AudioOut {
    shared: Option<Arc<Shared>>,
    _stream: Option<cpal::Stream>,
    out_rate: f64,
    in_rate: f64,
    /// posição fracionária da reamostragem e última amostra (para interpolar)
    frac: f64,
    last: [f32; 2],
    pub drc: bool,
    pub enabled: bool,
}

impl AudioOut {
    /// Saída muda (testes ocultos): aceita e descarta as amostras.
    pub fn null() -> AudioOut {
        AudioOut { shared: None, _stream: None, out_rate: 48000.0, in_rate: 48000.0, frac: 0.0, last: [0.0; 2], drc: false, enabled: false }
    }

    pub fn new(volume: f32) -> AudioOut {
        match Self::try_new(volume) {
            Ok(a) => a,
            Err(e) => {
                log::warn!("áudio indisponível: {e:#}");
                Self::null()
            }
        }
    }

    fn try_new(volume: f32) -> anyhow::Result<AudioOut> {
        let host = cpal::default_host();
        let dev = host.default_output_device().ok_or_else(|| anyhow::anyhow!("sem dispositivo de saída"))?;
        let cfg = dev.default_output_config()?;
        let rate = cfg.sample_rate().0 as f64;
        let channels = cfg.channels() as usize;
        // ~150 ms de buffer (estéreo)
        let shared = Arc::new(Shared {
            ring: Ring::new((rate * 0.15) as usize * 2),
            volume: AtomicU32::new(volume.to_bits()),
            muted: AtomicBool::new(false),
            underruns: AtomicUsize::new(0),
        });
        let sh = shared.clone();
        let err_fn = |e| log::warn!("erro de áudio: {e}");
        let stream_cfg: cpal::StreamConfig = cfg.clone().into();
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => dev.build_output_stream(
                &stream_cfg,
                move |out: &mut [f32], _| fill(&sh, out, channels, |v| v),
                err_fn,
                None,
            )?,
            cpal::SampleFormat::I16 => dev.build_output_stream(
                &stream_cfg,
                move |out: &mut [i16], _| fill(&sh, out, channels, |v| (v * 32767.0) as i16),
                err_fn,
                None,
            )?,
            f => anyhow::bail!("formato de áudio não suportado: {f:?}"),
        };
        stream.play()?;
        log::info!("áudio: {} Hz, {} canais", rate, channels);
        Ok(AudioOut { shared: Some(shared), _stream: Some(stream), out_rate: rate, in_rate: 48000.0, frac: 0.0, last: [0.0; 2], drc: true, enabled: true })
    }

    pub fn set_input_rate(&mut self, r: f64) {
        if r > 1000.0 {
            self.in_rate = r;
        }
    }

    pub fn set_volume(&self, v: f32) {
        if let Some(s) = &self.shared {
            s.volume.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
    }

    pub fn set_muted(&self, m: bool) {
        if let Some(s) = &self.shared {
            s.muted.store(m, Ordering::Relaxed);
        }
    }

    /// Descarta o que estiver no buffer (ex.: ao pausar/abrir o menu).
    pub fn clear(&mut self) {
        if let Some(s) = &self.shared {
            while s.ring.pop().is_some() {}
        }
    }

    /// Fração ocupada do buffer (0..1).
    pub fn fill(&self) -> f64 {
        self.shared.as_ref().map(|s| s.ring.len() as f64 / s.ring.cap as f64).unwrap_or(0.5)
    }

    /// Recebe amostras estéreo intercaladas do núcleo.
    pub fn push(&mut self, samples: &[i16]) {
        let Some(sh) = &self.shared else { return };
        if !self.enabled {
            return;
        }
        let mut ratio = self.in_rate / self.out_rate; // passos de entrada por amostra de saída
        if self.drc {
            // DRC: buffer acima da metade -> consome um pouco mais rápido.
            let fill = sh.ring.len() as f64 / sh.ring.cap as f64;
            ratio *= 1.0 + 0.005 * (2.0 * fill - 1.0);
        }
        let frames = samples.len() / 2;
        if frames == 0 {
            return;
        }
        let at = |i: isize| -> [f32; 2] {
            if i < 0 {
                self.last
            } else {
                let i = i as usize * 2;
                [samples[i] as f32 / 32768.0, samples[i + 1] as f32 / 32768.0]
            }
        };
        let mut pos = self.frac;
        while pos < frames as f64 {
            let i = pos.floor() as isize;
            let t = (pos - i as f64) as f32;
            let a = at(i - 1);
            let b = at(i);
            if sh.ring.free() < 2 {
                break;
            }
            sh.ring.push(a[0] + (b[0] - a[0]) * t);
            sh.ring.push(a[1] + (b[1] - a[1]) * t);
            pos += ratio;
        }
        // Quando a fila enche, o restante do bloco é descartado. Carregue
        // apenas a fase da interpolação, sem voltar a amostras descartadas.
        self.frac = (pos - frames as f64).max(0.0);
        self.last = at(frames as isize - 1);
    }

    pub fn underruns(&self) -> usize {
        self.shared.as_ref().map(|s| s.underruns.load(Ordering::Relaxed)).unwrap_or(0)
    }
}

fn fill<T: Copy>(sh: &Shared, out: &mut [T], channels: usize, conv: impl Fn(f32) -> T) {
    let vol = f32::from_bits(sh.volume.load(Ordering::Relaxed));
    let muted = sh.muted.load(Ordering::Relaxed);
    let mut under = false;
    for frame in out.chunks_mut(channels) {
        let (l, r) = match (sh.ring.pop(), sh.ring.pop()) {
            (Some(l), Some(r)) => (l, r),
            _ => {
                under = true;
                (0.0, 0.0)
            }
        };
        let (l, r) = if muted { (0.0, 0.0) } else { (l * vol, r * vol) };
        for (c, s) in frame.iter_mut().enumerate() {
            *s = conv(if c % 2 == 0 { l } else { r });
        }
    }
    if under {
        sh.underruns.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_resumes_after_a_full_output_buffer_drops_a_block() {
        let shared = Arc::new(Shared {
            ring: Ring::new(9),
            volume: AtomicU32::new(1.0_f32.to_bits()),
            muted: AtomicBool::new(false),
            underruns: AtomicUsize::new(0),
        });
        let mut audio = AudioOut::null();
        audio.shared = Some(shared.clone());
        audio.enabled = true;

        audio.push(&[1000; 8]);
        audio.push(&[0; 32]);
        let mut output = [0.0; 8];
        fill(&shared, &mut output, 2, |sample| sample);

        audio.push(&[16384; 8]);
        fill(&shared, &mut output, 2, |sample| sample);
        assert_eq!(&output[2..], &[0.5; 6]);
    }
}
