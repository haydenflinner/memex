package family.nina.app;

import android.content.SharedPreferences;
import android.util.Base64;

import org.json.JSONObject;

import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.Arrays;

import javax.crypto.Cipher;
import javax.crypto.SecretKeyFactory;
import javax.crypto.spec.GCMParameterSpec;
import javax.crypto.spec.PBEKeySpec;
import javax.crypto.spec.SecretKeySpec;

/**
 * The phone's local PIN vault. The PIN itself is never stored and never
 * logged. PBKDF2-SHA-256 derives a verifier and a wrap key; the wrap key
 * opens a random data key, and only that data key encrypts local bytes.
 * A PIN change therefore re-wraps one small key instead of every page.
 *
 * This is the same construction the web secrets format already names
 * (`PBKDF2-SHA-256` + AES-256-GCM). The verifier is offline-attackable
 * like every PIN verifier, so wrong answers back off exponentially here.
 */
final class PinLock {
    private static final String KDF = "PBKDF2WithHmacSHA256";
    private static final int KDF_ITERATIONS = 600_000;
    private static final int KEY_BITS = 512;
    private static final int DEK_BYTES = 32;
    private static final int IV_BYTES = 12;
    private static final byte[] MAGIC = new byte[]{'N', 'I', 'N', 'A', 'E', 'N', 'C', '1'};
    /** A short grace keeps an attachment picker or permission dialog from
     *  costing a PIN entry; leaving for longer locks the shell again. */
    static final long BACKGROUND_GRACE_MS = 30_000;

    private final SharedPreferences prefs;
    private final SecureRandom random = new SecureRandom();
    private byte[] dataKey;

    PinLock(SharedPreferences prefs) {
        this.prefs = prefs;
    }

    boolean isSet() {
        return prefs.getBoolean("pin.set", false);
    }

    boolean unlocked() {
        return dataKey != null;
    }

    /** Forget the in-memory key. Stored state stays: the next unlock
     *  derives the wrap key from the PIN again. */
    void lock() {
        if (dataKey != null) Arrays.fill(dataKey, (byte) 0);
        dataKey = null;
    }

    String statusJson() {
        try {
            JSONObject o = new JSONObject();
            o.put("set", isSet());
            o.put("unlocked", unlocked());
            o.put("lockedUntil", prefs.getLong("pin.until", 0));
            o.put("failures", prefs.getInt("pin.failures", 0));
            return o.toString();
        } catch (org.json.JSONException e) {
            return "{\"set\":" + isSet() + ",\"unlocked\":" + unlocked() + "}";
        }
    }

    static String pinProblem(String pin) {
        if (pin == null || pin.length() < 6) return "Use at least 6 digits.";
        if (pin.length() > 64) return "That PIN is too long.";
        for (int i = 0; i < pin.length(); i++) if (!Character.isDigit(pin.charAt(i))) return "Use digits only.";
        return null;
    }

    /** Create or replace the vault. The caller has already checked the
     *  confirmation; this method never sees why the PIN was chosen. */
    synchronized void setup(String pin) throws GeneralSecurityException {
        byte[] salt = randomBytes(16);
        byte[] derived = derive(pin, salt, KDF_ITERATIONS);
        byte[] verifier = Arrays.copyOfRange(derived, 0, 32);
        byte[] wrap = Arrays.copyOfRange(derived, 32, 64);
        byte[] fresh = randomBytes(DEK_BYTES);
        byte[] sealed = aead(true, wrap, fresh);
        prefs.edit()
            .putBoolean("pin.set", true)
            .putInt("pin.v", 1)
            .putInt("pin.iter", KDF_ITERATIONS)
            .putString("pin.salt", b64(salt))
            .putString("pin.verifier", b64(verifier))
            .putString("pin.dek", b64(sealed))
            .putInt("pin.failures", 0)
            .putLong("pin.until", 0)
            .apply();
        Arrays.fill(derived, (byte) 0);
        Arrays.fill(wrap, (byte) 0);
        Arrays.fill(verifier, (byte) 0);
        lock();
        dataKey = fresh;
    }

    /** Unlock with a PIN. Throws whose message is safe to show. */
    synchronized void unlock(String pin) throws GeneralSecurityException {
        long now = System.currentTimeMillis();
        long until = prefs.getLong("pin.until", 0);
        if (until > now) throw new GeneralSecurityException("Try again in " + Math.max(1, (until - now + 999) / 1000) + " s.");
        byte[] salt = unb64(prefs.getString("pin.salt", ""));
        byte[] verifier = unb64(prefs.getString("pin.verifier", ""));
        byte[] sealed = unb64(prefs.getString("pin.dek", ""));
        int iter = prefs.getInt("pin.iter", KDF_ITERATIONS);
        if (salt.length != 16 || verifier.length != 32 || sealed.length == 0 || iter < 1 || iter > 10 * KDF_ITERATIONS)
            throw new GeneralSecurityException("This phone's PIN data is damaged. Clear the app data and restore from your keycard.");
        byte[] derived = derive(pin, salt, iter);
        byte[] got = Arrays.copyOfRange(derived, 0, 32);
        byte[] wrap = Arrays.copyOfRange(derived, 32, 64);
        boolean good = MessageDigest.isEqual(got, verifier);
        byte[] key = null;
        if (good) {
            try {
                key = aead(false, wrap, sealed);
            } catch (GeneralSecurityException e) {
                good = false;
            }
        }
        Arrays.fill(derived, (byte) 0);
        Arrays.fill(got, (byte) 0);
        Arrays.fill(wrap, (byte) 0);
        if (!good || key == null) {
            int failures = prefs.getInt("pin.failures", 0) + 1;
            long wait = backoffMs(failures);
            prefs.edit().putInt("pin.failures", failures).putLong("pin.until", wait == 0 ? 0 : now + wait).apply();
            throw new GeneralSecurityException(wait == 0 ? "Wrong PIN." : "Wrong PIN. Try again in " + wait / 1000 + " s.");
        }
        prefs.edit().putInt("pin.failures", 0).putLong("pin.until", 0).apply();
        lock();
        dataKey = key;
    }

    /** Seconds-by-milliseconds backoff for a physical guessing attack.
     *  The first three mistakes are free; then 10 s, 30 s, 1 m, 5 m,
     *  capped at 15 m. No count or timestamp is secret. */
    static long backoffMs(int failures) {
        if (failures <= 3) return 0;
        if (failures == 4) return 10_000;
        if (failures == 5) return 30_000;
        if (failures == 6) return 60_000;
        if (failures == 7) return 300_000;
        return 900_000;
    }

    /** Encrypt bytes for local storage. The returned envelope is
     *  magic + iv + ciphertext/tag. */
    synchronized byte[] seal(byte[] plain) throws GeneralSecurityException {
        byte[] key = needKey();
        return aead(true, key, plain);
    }

    /** Open a `seal` envelope. Bytes without the magic are legacy
     *  plaintext and pass through: an upgrade must never strand pages. */
    synchronized byte[] open(byte[] stored) throws GeneralSecurityException {
        if (!sealed(stored)) return stored;
        byte[] key = needKey();
        return aead(false, key, stored);
    }

    static boolean sealed(byte[] stored) {
        if (stored == null || stored.length < MAGIC.length + IV_BYTES + 16) return false;
        for (int i = 0; i < MAGIC.length; i++) if (stored[i] != MAGIC[i]) return false;
        return true;
    }

    private byte[] needKey() throws GeneralSecurityException {
        if (dataKey == null) throw new GeneralSecurityException("locked");
        return dataKey;
    }

    private byte[] aead(boolean encrypt, byte[] key, byte[] input) throws GeneralSecurityException {
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        if (encrypt) {
            byte[] iv = randomBytes(IV_BYTES);
            c.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(key, "AES"), new GCMParameterSpec(128, iv));
            byte[] ct = c.doFinal(input);
            byte[] out = new byte[IV_BYTES + ct.length];
            System.arraycopy(iv, 0, out, 0, IV_BYTES);
            System.arraycopy(ct, 0, out, IV_BYTES, ct.length);
            return out;
        }
        if (input.length < IV_BYTES + 16) throw new GeneralSecurityException("sealed data is truncated");
        byte[] iv = Arrays.copyOfRange(input, 0, IV_BYTES);
        byte[] ct = Arrays.copyOfRange(input, IV_BYTES, input.length);
        c.init(Cipher.DECRYPT_MODE, new SecretKeySpec(key, "AES"), new GCMParameterSpec(128, iv));
        return c.doFinal(ct);
    }

    /** Encrypt bytes with the storage envelope magic. */
    synchronized byte[] sealStore(byte[] plain) throws GeneralSecurityException {
        byte[] body = seal(plain);
        byte[] out = new byte[MAGIC.length + body.length];
        System.arraycopy(MAGIC, 0, out, 0, MAGIC.length);
        System.arraycopy(body, 0, out, MAGIC.length, body.length);
        return out;
    }

    /** Open bytes with the storage envelope magic; legacy plaintext passes. */
    synchronized byte[] openStore(byte[] stored) throws GeneralSecurityException {
        if (!sealed(stored)) return stored;
        byte[] body = Arrays.copyOfRange(stored, MAGIC.length, stored.length);
        return aead(false, needKey(), body);
    }

    private static byte[] derive(String pin, byte[] salt, int iter) throws GeneralSecurityException {
        PBEKeySpec spec = new PBEKeySpec(pin.toCharArray(), salt, iter, KEY_BITS);
        byte[] out = SecretKeyFactory.getInstance(KDF).generateSecret(spec).getEncoded();
        spec.clearPassword();
        return out;
    }

    private byte[] randomBytes(int n) {
        byte[] out = new byte[n];
        random.nextBytes(out);
        return out;
    }

    static String b64(byte[] bytes) {
        return Base64.encodeToString(bytes, Base64.NO_WRAP);
    }

    static byte[] unb64(String s) {
        try {
            return Base64.decode(s, Base64.NO_WRAP);
        } catch (IllegalArgumentException e) {
            return new byte[0];
        }
    }
}
