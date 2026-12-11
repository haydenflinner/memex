package family.nina.glassesbridge

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import kotlin.math.sin

/** Smallest honest audio-return proof: synthesize and play a PCM ding.
 * If the glasses are the phone's Bluetooth media output, Android carries
 * it there; otherwise it audibly plays on the phone, proving the path. */
object PcmDing {
    fun play(sampleRate: Int = 16000, ms: Int = 140, hz: Double = 880.0) {
        val n = sampleRate * ms / 1000
        val pcm = ShortArray(n) { i ->
            val t = i.toDouble() / sampleRate
            val fade = minOf(1.0, i / (sampleRate * 0.015), (n - i) / (sampleRate * 0.04))
            (sin(2 * Math.PI * hz * t) * 0.3 * fade * Short.MAX_VALUE).toInt().toShort()
        }
        val track = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_ASSISTANT)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .build(),
            )
            .setAudioFormat(
                AudioFormat.Builder()
                    .setSampleRate(sampleRate)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                    .build(),
            )
            .setBufferSizeInBytes(pcm.size * 2)
            .setTransferMode(AudioTrack.MODE_STATIC)
            .build()
        track.write(pcm, 0, pcm.size)
        track.play()
        Thread {
            Thread.sleep(ms + 120L)
            runCatching {
                track.stop()
                track.release()
            }
        }.start()
    }
    /** Play one little-endian PCM16 buffer. The spike replies are mono
     * 16 kHz, but stereo/rate are carried so Nina voice can grow here. */
    fun playPcm(bytes: ByteArray, sampleRate: Int = 16000, channels: Int = 1) {
        val usable = bytes.size - bytes.size % 2
        if (usable <= 0) return
        val samples = usable / 2
        val pcm = ShortArray(samples)
        for (i in 0 until samples) {
            val lo = bytes[i * 2].toInt() and 0xff
            val hi = bytes[i * 2 + 1].toInt()
            pcm[i] = ((hi shl 8) or lo).toShort()
        }
        val mask = if (channels == 2) AudioFormat.CHANNEL_OUT_STEREO else AudioFormat.CHANNEL_OUT_MONO
        val track = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_ASSISTANT)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .build(),
            )
            .setAudioFormat(
                AudioFormat.Builder()
                    .setSampleRate(sampleRate)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(mask)
                    .build(),
            )
            .setBufferSizeInBytes(usable)
            .setTransferMode(AudioTrack.MODE_STATIC)
            .build()
        track.write(pcm, 0, pcm.size)
        track.play()
        val frames = samples / channels.coerceAtLeast(1)
        val ms = (frames * 1000L / sampleRate) + 160L
        Thread {
            Thread.sleep(ms)
            runCatching {
                track.stop()
                track.release()
            }
        }.start()
    }

}
