//! Voice codec for calls. Libopus (encode, decode, packet-loss
//! concealment, in-band FEC, DTX) plus RNNoise's speech probability for
//! the voice-activity gate. Mumble's pipeline, minus the network.
//!
//! The ABI is raw `extern "C"` over the module's own memory, no
//! wasm-bindgen: the decoder runs inside an AudioWorklet, whose global
//! scope has no TextDecoder for bindgen's glue. Each codec state owns
//! fixed buffers; JS writes input through the pointer an accessor hands
//! back, calls the op, and reads output the same way. Everything is
//! 48 kHz mono, 20 ms frames.

use nnnoiseless::DenoiseState;

#[cfg(target_arch = "wasm32")]
mod libc;

// libopus 1.5.2, vendored C (opus/, built by build.rs). The c2rust port
// on crates.io (`unsafe-libopus`, 1.3.1) was tried first: its SILK PLC
// saturates to full scale on a lost frame instead of fading.
#[repr(C)]
struct OpusEncoder {
    _p: [u8; 0],
}
#[repr(C)]
struct OpusDecoder {
    _p: [u8; 0],
}
extern "C" {
    fn opus_encoder_create(fs: i32, channels: i32, application: i32, error: *mut i32) -> *mut OpusEncoder;
    fn opus_encoder_ctl(st: *mut OpusEncoder, request: i32, ...) -> i32;
    fn opus_encode_float(st: *mut OpusEncoder, pcm: *const f32, frame: i32, data: *mut u8, max: i32) -> i32;
    fn opus_encoder_destroy(st: *mut OpusEncoder);
    fn opus_decoder_create(fs: i32, channels: i32, error: *mut i32) -> *mut OpusDecoder;
    fn opus_decoder_ctl(st: *mut OpusDecoder, request: i32, ...) -> i32;
    fn opus_decode_float(st: *mut OpusDecoder, data: *const u8, len: i32, pcm: *mut f32, frame: i32, fec: i32) -> i32;
    fn opus_decoder_destroy(st: *mut OpusDecoder);
}
// opus_defines.h
const OPUS_APPLICATION_VOIP: i32 = 2048;
const OPUS_SIGNAL_VOICE: i32 = 3001;
const OPUS_SET_BITRATE_REQUEST: i32 = 4002;
const OPUS_SET_COMPLEXITY_REQUEST: i32 = 4010;
const OPUS_SET_INBAND_FEC_REQUEST: i32 = 4012;
const OPUS_SET_PACKET_LOSS_PERC_REQUEST: i32 = 4014;
const OPUS_SET_DTX_REQUEST: i32 = 4016;
const OPUS_SET_VBR_CONSTRAINT_REQUEST: i32 = 4020;
const OPUS_SET_SIGNAL_REQUEST: i32 = 4024;
const OPUS_RESET_STATE: i32 = 4028;

pub const RATE: i32 = 48_000;
/// 20 ms. Mumble's default packet (two 10 ms frames).
pub const FRAME: usize = 960;
/// RFC 6716's largest single-frame packet.
pub const MAX_PACKET: usize = 1275;
/// A decode may hand back up to 120 ms.
const MAX_DECODE: usize = 5760;
const RNN_FRAME: usize = DenoiseState::FRAME_SIZE; // 480 = 10 ms

pub struct Enc {
    st: *mut OpusEncoder,
    rnn: Box<DenoiseState<'static>>,
    pcm: [f32; FRAME],
    out: [u8; MAX_PACKET],
    rnn_in: [f32; RNN_FRAME],
    rnn_out: [f32; RNN_FRAME],
    level: f32,
}

pub struct Dec {
    st: *mut OpusDecoder,
    inp: [u8; MAX_PACKET],
    pcm: [f32; MAX_DECODE],
}

/// A VoIP-tuned encoder at `bitrate` bps. Null when libopus refuses.
#[no_mangle]
pub extern "C" fn voice_enc_new(bitrate: i32, complexity: i32) -> *mut Enc {
    let mut err = 0;
    let st = unsafe { opus_encoder_create(RATE, 1, OPUS_APPLICATION_VOIP, &mut err) };
    if st.is_null() || err != 0 {
        return std::ptr::null_mut();
    }
    unsafe {
        opus_encoder_ctl(st, OPUS_SET_SIGNAL_REQUEST, OPUS_SIGNAL_VOICE);
        opus_encoder_ctl(st, OPUS_SET_COMPLEXITY_REQUEST, complexity.clamp(0, 10));
        // Constrained VBR: VBR's quality per bit, without the packet
        // sizes swinging with every phoneme.
        opus_encoder_ctl(st, OPUS_SET_VBR_CONSTRAINT_REQUEST, 1i32);
    }
    let e = Box::new(Enc {
        st,
        rnn: DenoiseState::new(),
        pcm: [0.0; FRAME],
        out: [0; MAX_PACKET],
        rnn_in: [0.0; RNN_FRAME],
        rnn_out: [0.0; RNN_FRAME],
        level: -100.0,
    });
    let e = Box::into_raw(e);
    voice_enc_tune(e, bitrate, 0, 0, 1);
    e
}

/// Bitrate, the loss rate FEC should plan for (0 = none, so no FEC bits
/// are spent), in-band FEC on/off, and DTX on/off.
#[no_mangle]
pub extern "C" fn voice_enc_tune(e: *mut Enc, bitrate: i32, loss_perc: i32, fec: i32, dtx: i32) {
    let Some(e) = (unsafe { e.as_mut() }) else { return };
    unsafe {
        opus_encoder_ctl(e.st, OPUS_SET_BITRATE_REQUEST, bitrate.clamp(6_000, 128_000));
        opus_encoder_ctl(e.st, OPUS_SET_PACKET_LOSS_PERC_REQUEST, loss_perc.clamp(0, 100));
        opus_encoder_ctl(e.st, OPUS_SET_INBAND_FEC_REQUEST, (fec != 0) as i32);
        opus_encoder_ctl(e.st, OPUS_SET_DTX_REQUEST, (dtx != 0) as i32);
    }
}

/// The 960-sample input frame JS fills before `analyze`/`encode`.
#[no_mangle]
pub extern "C" fn voice_enc_pcm(e: *mut Enc) -> *mut f32 {
    unsafe { e.as_mut() }.map_or(std::ptr::null_mut(), |e| e.pcm.as_mut_ptr())
}

/// RNNoise over the input frame's two 10 ms halves: the higher speech
/// probability (0..1). Also measures the frame's level (`voice_enc_level`).
/// The denoised audio is discarded. The browser's suppressor already
/// ran; this is only the classifier.
#[no_mangle]
pub extern "C" fn voice_enc_analyze(e: *mut Enc) -> f32 {
    let Some(e) = (unsafe { e.as_mut() }) else { return 0.0 };
    let mut energy = 0.0f32;
    let mut prob = 0.0f32;
    for half in 0..FRAME / RNN_FRAME {
        let src = &e.pcm[half * RNN_FRAME..(half + 1) * RNN_FRAME];
        for (d, s) in e.rnn_in.iter_mut().zip(src) {
            energy += s * s;
            // RNNoise is trained on 16-bit-scaled samples.
            *d = s * 32768.0;
        }
        prob = prob.max(e.rnn.process_frame(&mut e.rnn_out, &e.rnn_in));
    }
    e.level = 10.0 * (energy / FRAME as f32 + 1e-10).log10();
    prob
}

/// dBFS of the frame last analyzed.
#[no_mangle]
pub extern "C" fn voice_enc_level(e: *mut Enc) -> f32 {
    unsafe { e.as_ref() }.map_or(-100.0, |e| e.level)
}

/// Encode the input frame; the packet's length (bytes at `voice_enc_out`),
/// or a negative libopus error. With DTX on, silence yields 1–2 byte
/// packets the decoder turns into comfort noise.
#[no_mangle]
pub extern "C" fn voice_enc_encode(e: *mut Enc) -> i32 {
    let Some(e) = (unsafe { e.as_mut() }) else { return -1 };
    unsafe { opus_encode_float(e.st, e.pcm.as_ptr(), FRAME as i32, e.out.as_mut_ptr(), MAX_PACKET as i32) }
}

/// Forget stream state. A talk spurt starts from a reset encoder, and
/// the receiver resets its decoder at the same packet, so the two never
/// disagree about history neither side sent.
#[no_mangle]
pub extern "C" fn voice_enc_reset(e: *mut Enc) {
    if let Some(e) = unsafe { e.as_mut() } {
        unsafe { opus_encoder_ctl(e.st, OPUS_RESET_STATE) };
    }
}

#[no_mangle]
pub extern "C" fn voice_enc_out(e: *mut Enc) -> *const u8 {
    unsafe { e.as_ref() }.map_or(std::ptr::null(), |e| e.out.as_ptr())
}

#[no_mangle]
pub extern "C" fn voice_enc_free(e: *mut Enc) {
    if e.is_null() {
        return;
    }
    let e = unsafe { Box::from_raw(e) };
    unsafe { opus_encoder_destroy(e.st) };
}

#[no_mangle]
pub extern "C" fn voice_dec_new() -> *mut Dec {
    let mut err = 0;
    let st = unsafe { opus_decoder_create(RATE, 1, &mut err) };
    if st.is_null() || err != 0 {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(Dec { st, inp: [0; MAX_PACKET], pcm: [0.0; MAX_DECODE] }))
}

/// Where JS writes a packet before `voice_dec_decode`.
#[no_mangle]
pub extern "C" fn voice_dec_in(d: *mut Dec) -> *mut u8 {
    unsafe { d.as_mut() }.map_or(std::ptr::null_mut(), |d| d.inp.as_mut_ptr())
}

#[no_mangle]
pub extern "C" fn voice_dec_pcm(d: *mut Dec) -> *const f32 {
    unsafe { d.as_ref() }.map_or(std::ptr::null(), |d| d.pcm.as_ptr())
}

/// Decode into `voice_dec_pcm`; samples produced, or a negative error.
///   len > 0, fec = 0, the packet in `voice_dec_in`.
///   len > 0, fec = 1, the frame *before* that packet, rebuilt from its
///                      in-band FEC (falls back to PLC when it has none).
///   len = 0. Conceal one lost 20 ms frame (PLC).
#[no_mangle]
pub extern "C" fn voice_dec_decode(d: *mut Dec, len: i32, fec: i32) -> i32 {
    let Some(d) = (unsafe { d.as_mut() }) else { return -1 };
    let len = len.clamp(0, MAX_PACKET as i32);
    let data = if len == 0 { std::ptr::null() } else { d.inp.as_ptr() };
    // FEC and PLC must ask for exactly the lost frame's duration; a
    // plain decode may take a packet of any length up to 120 ms.
    let want = if len == 0 || fec != 0 { FRAME } else { MAX_DECODE };
    unsafe { opus_decode_float(d.st, data, len, d.pcm.as_mut_ptr(), want as i32, (fec != 0) as i32) }
}

/// Forget stream state. A new talk spurt from a restarted sender.
#[no_mangle]
pub extern "C" fn voice_dec_reset(d: *mut Dec) {
    if let Some(d) = unsafe { d.as_mut() } {
        unsafe { opus_decoder_ctl(d.st, OPUS_RESET_STATE) };
    }
}

#[no_mangle]
pub extern "C" fn voice_dec_free(d: *mut Dec) {
    if d.is_null() {
        return;
    }
    let d = unsafe { Box::from_raw(d) };
    unsafe { opus_decoder_destroy(d.st) };
}

#[cfg(test)]
mod tests;
