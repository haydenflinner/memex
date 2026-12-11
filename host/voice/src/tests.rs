use super::*;

/// A voiced, speech-ish signal: a 140 Hz pulse train through a couple of
/// formant-ish sines, amplitude-modulated at syllable rate.
fn speechy(n: usize, t0: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let t = (t0 + i) as f32 / RATE as f32;
            let f0 = 140.0 * (1.0 + 0.1 * (2.0 * std::f32::consts::PI * 3.0 * t).sin());
            let mut v = 0.0;
            for h in 1..12 {
                let hf = f0 * h as f32;
                let formant = (-((hf - 700.0) / 300.0).powi(2)).exp() + 0.6 * (-((hf - 1200.0) / 400.0).powi(2)).exp();
                v += formant * (2.0 * std::f32::consts::PI * hf * t).sin();
            }
            let env = 0.5 + 0.5 * (2.0 * std::f32::consts::PI * 4.0 * t).sin().abs();
            0.2 * env * v
        })
        .collect()
}

fn rms(xs: &[f32]) -> f32 {
    (xs.iter().map(|x| x * x).sum::<f32>() / xs.len().max(1) as f32).sqrt()
}

fn encode_frames(e: *mut Enc, frames: usize) -> Vec<Vec<u8>> {
    (0..frames)
        .map(|k| {
            let src = speechy(FRAME, k * FRAME);
            unsafe { std::slice::from_raw_parts_mut(voice_enc_pcm(e), FRAME) }.copy_from_slice(&src);
            voice_enc_analyze(e);
            let n = voice_enc_encode(e);
            assert!(n > 0, "encode failed: {n}");
            unsafe { std::slice::from_raw_parts(voice_enc_out(e), n as usize) }.to_vec()
        })
        .collect()
}

fn decode(d: *mut Dec, pkt: Option<&[u8]>, fec: bool) -> Vec<f32> {
    let len = match pkt {
        Some(p) => {
            unsafe { std::slice::from_raw_parts_mut(voice_dec_in(d), p.len()) }.copy_from_slice(p);
            p.len() as i32
        }
        None => 0,
    };
    let n = voice_dec_decode(d, len, fec as i32);
    assert!(n > 0, "decode failed: {n}");
    unsafe { std::slice::from_raw_parts(voice_dec_pcm(d), n as usize) }.to_vec()
}

#[test]
fn roundtrip_keeps_the_signal() {
    let e = voice_enc_new(32_000, 9);
    let d = voice_dec_new();
    let pkts = encode_frames(e, 50);
    let out: Vec<f32> = pkts.iter().flat_map(|p| decode(d, Some(p), false)).collect();
    assert_eq!(out.len(), 50 * FRAME);
    // Skip codec warm-up; the decoded level tracks the input's.
    let src = speechy(40 * FRAME, 10 * FRAME);
    let got = rms(&out[10 * FRAME..]);
    let want = rms(&src);
    assert!((got / want - 1.0).abs() < 0.35, "rms {got} vs {want}");
    voice_enc_free(e);
    voice_dec_free(d);
}

#[test]
fn fec_rebuilds_a_lost_frame_when_loss_is_planned_for() {
    let e = voice_enc_new(32_000, 9);
    voice_enc_tune(e, 32_000, 20, 1, 0);
    let d = voice_dec_new();
    let pkts = encode_frames(e, 40);
    for p in &pkts[..30] {
        decode(d, Some(p), false);
    }
    // Packet 30 lost: rebuild it from 31's FEC, then decode 31 itself.
    let rebuilt = decode(d, Some(&pkts[31]), true);
    assert_eq!(rebuilt.len(), FRAME);
    assert!(rms(&rebuilt) > 0.02, "FEC frame is near-silent: {}", rms(&rebuilt));
    assert_eq!(decode(d, Some(&pkts[31]), false).len(), FRAME);
    voice_enc_free(e);
    voice_dec_free(d);
}

#[test]
fn plc_fills_a_gap_and_fades() {
    let e = voice_enc_new(32_000, 9);
    let d = voice_dec_new();
    for p in &encode_frames(e, 20) {
        decode(d, Some(p), false);
    }
    let first = decode(d, None, false);
    assert_eq!(first.len(), FRAME);
    assert!(rms(&first) > 0.01, "PLC went silent at once");
    // libopus fades a concealed stream out; the jitter buffer gives up
    // on a stalled stream well before this (and fades it itself).
    let levels: Vec<f32> = (0..50).map(|_| rms(&decode(d, None, false))).collect();
    assert!(levels[49] < rms(&first) * 0.1, "PLC never decays: {levels:?}");
    voice_dec_free(d);
    voice_enc_free(e);
}

#[test]
fn dtx_shrinks_silence() {
    let e = voice_enc_new(32_000, 9);
    let mut sizes = vec![];
    for _ in 0..60 {
        unsafe { std::slice::from_raw_parts_mut(voice_enc_pcm(e), FRAME) }.fill(0.0);
        voice_enc_analyze(e);
        sizes.push(voice_enc_encode(e));
    }
    // DTX: 1-byte packets, with a full refresh frame every 400 ms.
    let tiny = sizes[30..].iter().filter(|&&n| n <= 3).count();
    assert!(tiny >= 26, "silence packets {:?}", &sizes[30..]);
    voice_enc_free(e);
}

#[test]
fn rnnoise_hears_speech_not_silence() {
    let e = voice_enc_new(32_000, 9);
    let pcm = || unsafe { std::slice::from_raw_parts_mut(voice_enc_pcm(e), FRAME) };
    let mut quiet = 0.0f32;
    for _ in 0..30 {
        pcm().fill(0.0);
        quiet = quiet.max(voice_enc_analyze(e));
    }
    assert!(quiet < 0.2, "silence prob {quiet}");
    assert!(voice_enc_level(e) < -90.0);
    pcm().copy_from_slice(&speechy(FRAME, 0));
    voice_enc_analyze(e);
    assert!(voice_enc_level(e) > -30.0, "level {}", voice_enc_level(e));
    voice_enc_free(e);
}
