package family.nina.app;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Typeface;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.text.InputType;
import android.view.View;
import android.view.WindowInsets;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.webkit.ConsoleMessage;
import android.webkit.JavascriptInterface;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.webkit.PermissionRequest;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.GeolocationPermissions;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.io.File;
import java.io.ByteArrayOutputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;

import org.json.JSONObject;
import org.json.JSONTokener;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.UUID;

/**
 * The whole shell: one WebView running the Nina web UI from the APK's
 * assets, a JavaScript interface to the Rust core, and the phone
 * plumbing (back, insets, pause, links).
 *
 * The page loads from https://appassets.androidplatform.net/, the host
 * Android reserves for app-served content. The origin must never change:
 * IndexedDB, which holds the person's keys and pages, is keyed by it.
 */
public final class MainActivity extends Activity {
    private static final String GUARDIAN_ISSUER = "guardian.issuer";
    static final String HOST = "appassets.androidplatform.net";
    static final String ORIGIN = "https://" + HOST;

    private static final int MIC_REQUEST = 731;
    private static final int WEB_CAPTURE_REQUEST = 732;
    private static final int SENSOR_REQUEST = 733;
    private static final int ATTACH_REQUEST = 734;

    AndroidHost androidHost;
    private WebView web;
    boolean unlocked() { return pinOverlay == null && (!pinLock.isSet() || pinLock.unlocked()); }

    private void operatorStandby(boolean enable) {
        if (enable && Build.VERSION.SDK_INT >= 33 && !hasPermission(Manifest.permission.POST_NOTIFICATIONS)) {
            requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, 752);
            return;
        }
        if (enable && !androidHost.calls.notifications()) {
            android.widget.Toast.makeText(this, "Allow Operator call notifications in Settings.", android.widget.Toast.LENGTH_LONG).show();
        } else androidHost.calls.standby(enable);
        dialer.refreshStandby();
    }
    private Assets assets;
    private VoiceCapture voice;
    private TripSensors sensors;
    private boolean requestingMic;
    private PermissionRequest pendingWebCapture;
    private boolean requestingWebCapture;
    private GeolocationPermissions.Callback pendingGeoCallback;
    private String pendingGeoOrigin = "";
    private Button voiceButton;
    private SharedPreferences prefs;
    private Dialer dialer;
    private CapturePanel capture;
    private VoiceJournal voiceJournal;
    private boolean outboxBusy;
    private LinearLayout rootLayout;
    private FrameLayout webHolder;
    private LinearLayout phoneTabs;
    private LinearLayout bottomBar;
    private FrameLayout shellFrame;
    private PinLock pinLock;
    private View pinOverlay;
    private boolean webStarted;
    private long backgroundedAt;
    /** The native surface over the WebView: "", "phone" or "capture". */
    private String nativeTab = "";
    /** Inside Phone: its keypad, or a web surface the Phone hub renders. */
    private String phoneSurface = "keypad";
    private final HashMap<String, Button> navButtons = new HashMap<>();
    private final HashMap<String, Button> phoneButtons = new HashMap<>();
    private final Handler ui = new Handler(Looper.getMainLooper());
    private volatile boolean alive;
    /** Between onStart and onStop. The shell's own timers run only then. */
    private volatile boolean shown;
    /** The running activity, for the push service (which has no page of its own). */
    private static java.lang.ref.WeakReference<MainActivity> live = new java.lang.ref.WeakReference<>(null);

    /** Whether the app is on screen: a ring push then rings through the page. */
    static boolean inFront() {
        MainActivity a = live.get();
        return a != null && a.alive && a.shown;
    }

    /** Tell the page that the push endpoint changed, so it registers it again. */
    static void pushEndpointChanged() {
        MainActivity a = live.get();
        if (a == null || !a.alive) return;
        a.runOnUiThread(() -> {
            if (a.web != null) a.web.evaluateJavascript("window.dispatchEvent(new Event('nina-push-endpoint'))", null);
        });
    }
    /** Held for a few seconds around data from the core while the app is in the background. */
    private PowerManager.WakeLock dataWake;
    private PrivateDrawing privateDrawing;
    private boolean launchKeypad;
    private boolean onboardingLocked = true;

    static DeviceGrant deviceGrant(android.content.Context context) {
        return DeviceGrant.fromRestriction(context.getSharedPreferences("nina", MODE_PRIVATE)
            .getBoolean(DeviceGrant.PREF, false));
    }

    private boolean ordinaryLaunch() {
        Intent i = getIntent();
        return i != null && Intent.ACTION_MAIN.equals(i.getAction()) && fragmentOf(i).isEmpty()
            && !i.hasExtra("library") && !fullLaunch();
    }

    private boolean fullLaunch() {
        Intent i = getIntent();
        return i != null && Intent.ACTION_MAIN.equals(i.getAction()) && "full".equals(i.getStringExtra("mode"));
    }

    private boolean tablet() {
        return getResources().getConfiguration().smallestScreenWidthDp >= 600;
    }

    private String webLaunchUrl() {
        String fragment = fragmentOf(getIntent());
        String query = fullLaunch() && fragment.isEmpty() ? "?mode=full" : deviceGrant(this).launchQuery(ordinaryLaunch(), tablet());
        return ORIGIN + "/index.html" + query + fragment;
    }

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        prefs = getSharedPreferences("nina", MODE_PRIVATE);
        pinLock = new PinLock(prefs);
        DeviceGrant grant = deviceGrant(this);
        if (!grant.allowsNetwork()) {
            showPrivateDrawing();
            backButton();
            return;
        }
        launchKeypad = saved == null && grant.opensKeypad(ordinaryLaunch(), tablet());
        startFullShell();
        backButton();
    }

    private void startFullShell() {
        Native.init(isEmulator() ? "10.0.2.2" : "");
        VoiceJournal.Cipher pinCipher = new VoiceJournal.Cipher() {
            @Override public boolean active() { return pinLock.unlocked(); }
            @Override public boolean sealed(byte[] bytes) { return PinLock.sealed(bytes); }
            @Override public byte[] seal(byte[] bytes) throws java.io.IOException {
                try { return pinLock.sealStore(bytes); }
                catch (Exception e) { throw new java.io.IOException(e); }
            }
            @Override public byte[] open(byte[] bytes) throws java.io.IOException {
                try { return pinLock.openStore(bytes); }
                catch (Exception e) { throw new java.io.IOException(e); }
            }
        };
        rememberLibrary(getIntent(), prefs);
        assets = new Assets(this, prefs, getString(R.string.default_library), isEmulator(), pinCipher);

        // DevTools only in a debug build: in a release build any USB host
        // could read IndexedDB, the device key and an unsaved keycard
        // included (security audit 2026-12-04 H5). emu-check and the
        // phone e2e run debug builds.
        WebView.setWebContentsDebuggingEnabled(BuildConfig.DEBUG);
        int fg = getColor(R.color.fg);
        voiceJournal = new VoiceJournal(new File(getFilesDir(), "voice-outbox"), pinCipher);
        voice = new VoiceCapture(this, ui, new VoiceCapture.Listener() {
            @Override public void voiceState(String json) { MainActivity.this.voiceState(json); }
            @Override public void voiceQueued() { ui.post(MainActivity.this::kickOutbox); }
        }, voiceJournal);
        sensors = new TripSensors(this);
        androidHost = new AndroidHost(this);
        androidHost.view(getIntent());
        web = buildWebView();

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        LinearLayout content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);
        phoneTabs = phoneTabs();
        phoneTabs.setVisibility(View.GONE);
        content.addView(phoneTabs, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(52)));
        webHolder = new FrameLayout(this);
        webHolder.addView(web, new FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        content.addView(webHolder, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));
        View navLine = new View(this);
        navLine.setBackgroundColor(getColor(R.color.line));
        dialer = new Dialer(this, new Dialer.Host() {
            @Override public void standby(boolean enable) { operatorStandby(enable); }
            @Override public void call(String number) { placeCall(number); }
            @Override public void endCall() { MainActivity.this.endCall(); }
            @Override public void showWeb() { showNativeTab(""); }
        }, fg, getColor(R.color.mark), getColor(R.color.bg));
        dialer.view().setVisibility(View.GONE);
        content.addView(dialer.view(), new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));
        capture = new CapturePanel(this, new CapturePanel.Host() {
            @Override public void toggle() { voice.toggle(); }
            @Override public void attach() { pickAttachments(); }
            @Override public void scan() {
                showNativeTab("");
                sendView("scan");
            }
        }, fg, getColor(R.color.mark), getColor(R.color.bg));
        capture.view().setVisibility(View.GONE);
        content.addView(capture.view(), new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));
        rootLayout = content;
        root.addView(content, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));
        shellFrame = new FrameLayout(this);
        shellFrame.addView(root, new FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        PhoneDesk.setListener(this::phoneState);
        PhoneDesk.register(this);
        root.addView(navLine, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, Math.max(1, dp(1))));
        bottomBar = bottomNav();
        root.addView(bottomBar, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(64)));
        setContentView(shellFrame);
        fitInsets(root);

        alive = true;
        shown = true;
        live = new java.lang.ref.WeakReference<>(this);
        Thread pump = new Thread(this::pump, "nina-pump");
        pump.setDaemon(true);
        pump.start();
        ui.postDelayed(this::pollNav, 800);
        ui.postDelayed(this::outboxTick, 1500);
        capture.onState(voice.stateJson());

        if (pinLock.isSet() && !pinLock.unlocked()) showPinUnlock();
        else startWeb();
        handleShare(getIntent());
        handlePhoneIntent(getIntent());
    }


    /** Load the page once the PIN gate allows it. The WebView object is
     * built either way so the shell's plumbing never nulls out, but no
     * origin storage is touched before the first unlock. */
    private void startWeb() {
        if (webStarted || web == null || !deviceGrant(this).allowsNetwork()) return;
        webStarted = true;
        web.loadUrl(webLaunchUrl());
        maybeOpenKeypad();
    }

    private void maybeOpenKeypad() {
        if (!DeviceGrant.keypadReady(launchKeypad, onboardingLocked, pinLock.isSet() && pinLock.unlocked(), pinOverlay != null)) return;
        launchKeypad = false;
        showNativeTab("phone");
    }

    private void showPrivateDrawing() {
        shellFrame = new FrameLayout(this);
        LinearLayout stack = new LinearLayout(this);
        stack.setOrientation(LinearLayout.VERTICAL);
        stack.setBackgroundColor(getColor(R.color.bg));
        privateDrawing = new PrivateDrawing(this);
        stack.addView(privateDrawing, new LinearLayout.LayoutParams(-1, 0, 1f));
        TextView status = new TextView(this);
        status.setText("Private drawing · On this device only");
        status.setTextColor(getColor(R.color.fg));
        status.setGravity(android.view.Gravity.CENTER);
        stack.addView(status);
        privateDrawing.onSaveError(() -> status.setText("Couldn't save the drawing on this device."));
        LinearLayout tools = new LinearLayout(this);
        stack.addView(tools, new LinearLayout.LayoutParams(-1, dp(52)));
        drawingTool(tools, "Pen", () -> privateDrawing.usePen(0xff25252e));
        drawingTool(tools, "Blue", () -> privateDrawing.usePen(0xff1455bf));
        drawingTool(tools, "Eraser", () -> privateDrawing.usePen(Color.WHITE));
        drawingTool(tools, "Undo", privateDrawing::undo);
        drawingTool(tools, "Guardian", () -> guardianPrompt(false));
        shellFrame.addView(stack);
        setContentView(shellFrame);
        fitInsets(shellFrame);
    }

    private void drawingTool(LinearLayout tools, String title, Runnable action) {
        Button button = navButton("", title, title);
        button.setOnClickListener(v -> action.run());
        tools.addView(button);
    }

    private void guardianPrompt(boolean restrict) {
        if (!pinLock.isSet() || pinOverlay != null || (restrict && !pinLock.unlocked())) return;
        String title = restrict ? "Enable private drawing" : "Restore full " + brand();
        String issuer = prefs.getString(GUARDIAN_ISSUER, "");
        if (issuer.isEmpty()) {
            guardianPin(restrict, title);
            return;
        }
        LinearLayout box = pinCard();
        int fg = getColor(R.color.fg);
        box.addView(pinText(title, 30, fg, 0));
        box.addView(pinText("Copy this request to the guardian's " + brand() + " device and paste its signed grant here.", 17, fg, 12));
        String request = (restrict ? "drawing-only:" : "full:") + java.util.UUID.randomUUID();
        TextView code = pinText(request, 16, fg, 12);
        code.setTextIsSelectable(true);
        box.addView(code);
        EditText token = guardianField("Signed grant");
        box.addView(token);
        TextView error = pinText("", 15, CapturePanel.RED, 10);
        box.addView(error);
        Button apply = pinButton("Apply signed grant", true);
        box.addView(apply);
        apply.setOnClickListener(v -> {
            String wire = token.getText().toString().trim();
            if (wire.length() > 4096 || !Native.verifyGuardian(wire, issuer, request, System.currentTimeMillis())) {
                error.setText("This grant is not valid for this request.");
                return;
            }
            token.setText("");
            removePinOverlay();
            applyGuardianProfile(restrict);
        });
        Button pin = pinButton("Use PIN instead", false);
        box.addView(pin);
        pin.setOnClickListener(v -> guardianPin(restrict, title));
        Button cancel = pinButton("Cancel", false);
        box.addView(cancel);
        cancel.setOnClickListener(v -> dismissPinOverlay());
    }

    private void guardianPin(boolean restrict, String title) {
        showPinPrompt(title, restrict
            ? "Close pages, sharing, calls and sync. Drawing stays on this device."
            : "Reopen the full app. Private drawings stay separate.",
            restrict ? "Enable" : "Restore", true, () -> applyGuardianProfile(restrict));
    }

    private EditText guardianField(String hint) {
        EditText field = new EditText(this);
        field.setHint(hint);
        field.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        field.setMaxLines(3);
        return field;
    }

    private void configureGuardian() {
        if (!deviceGrant(this).allowsNetwork() || !pinLock.isSet() || !pinLock.unlocked() || pinOverlay != null) return;
        showPinPrompt("Guardian signing key", "Enter your " + brand() + " PIN to change which device can sign grants.",
            "Continue", true, () -> {
                LinearLayout box = pinCard();
                int fg = getColor(R.color.fg);
                box.addView(pinText("Guardian signing key", 30, fg, 0));
                box.addView(pinText("Paste the key ID shown on the guardian's " + brand() + " device, or leave it blank for PIN only.", 17, fg, 12));
                EditText key = guardianField("Guardian key ID");
                key.setText(prefs.getString(GUARDIAN_ISSUER, ""));
                box.addView(key);
                TextView error = pinText("", 15, CapturePanel.RED, 10);
                box.addView(error);
                Button save = pinButton("Save", true);
                box.addView(save);
                save.setOnClickListener(v -> {
                    if (!pinLock.unlocked()) {
                        showPinUnlock();
                        return;
                    }
                    String value = key.getText().toString().trim();
                    if (!value.isEmpty() && !value.matches("[0-9a-f]{64}")) {
                        error.setText("Enter a 64-character guardian key ID.");
                    } else if (prefs.edit().putString(GUARDIAN_ISSUER, value).commit()) {
                        removePinOverlay();
                    } else {
                        error.setText("Couldn't save the guardian key.");
                    }
                });
                Button cancel = pinButton("Cancel", false);
                box.addView(cancel);
                cancel.setOnClickListener(v -> dismissPinOverlay());
            });
    }

    private void applyGuardianProfile(boolean restrict) {
        if (!prefs.edit().putBoolean(DeviceGrant.PREF, restrict).commit()) {
            android.widget.Toast.makeText(this, "The device grant couldn't be saved.", android.widget.Toast.LENGTH_LONG).show();
            return;
        }
        if (restrict) {
            androidHost.close();
            alive = false;
            endCall();
            PhoneDesk.setListener(null);
            if (web != null) {
                web.stopLoading();
                webHolder.removeView(web);
                web.destroy();
                web = null;
            }
            Native.callSync("{\"op\":\"reset\"}");
            pinLock.lock();
            recreate();
        } else {
            privateDrawing.finishStroke();
            privateDrawing = null;
            setIntent(new Intent());
            startFullShell();
        }
    }

    private void pinEvent(String state) {
        if (web != null) web.evaluateJavascript("window.__ninaPinEvent&&window.__ninaPinEvent({state:" + jsString(state) + "})", null);
    }

    private void removePinOverlay() {
        if (pinOverlay != null) shellFrame.removeView(pinOverlay);
        pinOverlay = null;
    }

    private void dismissPinOverlay() {
        removePinOverlay();
        if (privateDrawing == null && pinLock.isSet() && !pinLock.unlocked()) showPinUnlock();
    }

    private TextView pinText(String text, float size, int color, int topDp) {
        TextView t = new TextView(this);
        t.setText(text);
        t.setTextSize(size);
        t.setTextColor(color);
        t.setLineSpacing(0, 1.12f);
        if (size >= 26) {
            t.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
            t.setLetterSpacing(-0.01f);
        }
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(topDp);
        t.setLayoutParams(lp);
        return t;
    }

    private EditText pinField(String hint) {
        EditText e = new EditText(this);
        e.setHint(hint);
        e.setInputType(InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD);
        e.setImeOptions(EditorInfo.IME_ACTION_NEXT);
        e.setSingleLine(true);
        e.setTextSize(24);
        e.setTextColor(getColor(R.color.fg));
        e.setHintTextColor(getColor(R.color.muted));
        e.setBackgroundTintList(android.content.res.ColorStateList.valueOf(getColor(R.color.mark)));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(14);
        e.setLayoutParams(lp);
        return e;
    }

    private Button pinButton(String label, boolean primary) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextSize(16);
        b.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        if (primary) Look.primary(b, getColor(R.color.mark_fill), getColor(R.color.on_mark), dp(14));
        else Look.secondary(b, getColor(R.color.fg), getColor(R.color.surface), getColor(R.color.line), getColor(R.color.mark), dp(14), Math.max(1, dp(1)));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(52));
        lp.topMargin = dp(16);
        b.setLayoutParams(lp);
        return b;
    }

    private LinearLayout pinCard() {
        removePinOverlay();
        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setGravity(android.view.Gravity.CENTER_HORIZONTAL);
        box.setPadding(dp(28), dp(76), dp(28), dp(36));
        scroll.addView(box, new ScrollView.LayoutParams(ScrollView.LayoutParams.MATCH_PARENT, ScrollView.LayoutParams.WRAP_CONTENT));
        pinOverlay = scroll;
        scroll.setBackgroundColor(getColor(R.color.bg));
        shellFrame.addView(scroll, new FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        return box;
    }

    private void showKeyboard(EditText field) {
        field.requestFocus();
        ui.postDelayed(() -> {
            InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
            if (imm != null) imm.showSoftInput(field, InputMethodManager.SHOW_IMPLICIT);
        }, 180);
    }

    /** The returning-user gate. Wrong answers back off in PinLock; this
     * view only carries its safe message and never sees the old PIN. */
    private void showPinUnlock() {
        showPinPrompt("Welcome back", "Enter your " + brand() + " PIN to open this device.", "Open", false, () -> {
            startWeb();
            maybeOpenKeypad();
            pinEvent("unlocked");
            androidHost.calls.resume();
        });
    }

    private void showPinPrompt(String title, String detail, String submit, boolean dismissible, Runnable onAuthenticated) {
        LinearLayout box = pinCard();
        int fg = getColor(R.color.fg);
        box.addView(pinText(title, 30, fg, 0));
        box.addView(pinText(detail, 17, fg, 12));
        EditText pin = pinField("PIN");
        box.addView(pin);
        TextView err = pinText("", 15, CapturePanel.RED, 10);
        box.addView(err);
        Button open = pinButton(submit, true);
        box.addView(open);
        Button cancel = pinButton("Cancel", false);
        if (dismissible) {
            box.addView(cancel);
            cancel.setOnClickListener(v -> dismissPinOverlay());
        }
        Runnable tryOpen = () -> {
            if (!open.isEnabled()) return;
            String text = pin.getText().toString();
            if (text.isEmpty()) {
                err.setText("Enter your PIN.");
                showKeyboard(pin);
                return;
            }
            pin.setText("");
            open.setEnabled(false);
            cancel.setEnabled(false);
            err.setText("Opening…");
            new Thread(() -> {
                String problem = null;
                try {
                    pinLock.unlock(text);
                } catch (Exception e) {
                    problem = e.getMessage() == null ? "Wrong PIN." : e.getMessage();
                }
                final String show = problem;
                ui.post(() -> {
                    open.setEnabled(true);
                    cancel.setEnabled(true);
                    if (show == null) {
                        removePinOverlay();
                        onAuthenticated.run();
                    } else {
                        err.setText(show);
                        showKeyboard(pin);
                    }
                });
            }, "pin-unlock").start();
        };
        open.setOnClickListener(v -> tryOpen.run());
        pin.setOnEditorActionListener((v, action, event) -> {
            tryOpen.run();
            return true;
        });
        box.addView(pinText("Your PIN keeps this phone's " + brand() + " secrets closed. It never leaves the phone.", 14, getColor(R.color.muted), 24));
        showKeyboard(pin);
    }

    /** First-run setup, opened by the web wizard only after the person
     * exists. No cancel button: a first-run user can leave the app, but a
     * button labeled skip would silently mean plaintext at rest. */
    private void showPinSetup() {
        LinearLayout box = pinCard();
        int fg = getColor(R.color.fg);
        box.addView(pinText("Choose your PIN", 30, fg, 0));
        box.addView(pinText("Six digits or more. You will use it to open " + brand() + " on this phone.", 17, fg, 12));
        EditText first = pinField("PIN");
        EditText second = pinField("PIN again");
        box.addView(first);
        box.addView(second);
        TextView err = pinText("", 15, CapturePanel.RED, 10);
        box.addView(err);
        Button save = pinButton("Set PIN", true);
        box.addView(save);
        Runnable finish = () -> {
            String a = first.getText().toString();
            String b = second.getText().toString();
            String problem = PinLock.pinProblem(a);
            if (problem != null) {
                err.setText(problem);
                showKeyboard(first);
                return;
            }
            if (!a.equals(b)) {
                err.setText("The two PINs do not match.");
                second.setText("");
                showKeyboard(second);
                return;
            }
            save.setEnabled(false);
            err.setText("Locking this phone…");
            new Thread(() -> {
                boolean good;
                try {
                    pinLock.setup(a);
                    good = true;
                } catch (Exception e) {
                    good = false;
                    Native.log("pin setup failed: " + e);
                }
                final boolean done = good;
                ui.post(() -> {
                    save.setEnabled(true);
                    if (done) {
                        first.setText("");
                        second.setText("");
                        removePinOverlay();
                        startWeb();
                        maybeOpenKeypad();
                        pinEvent("set");
                    } else {
                        err.setText("The PIN could not be saved. Try again.");
                        showKeyboard(first);
                    }
                });
            }, "pin-setup").start();
        };
        save.setOnClickListener(v -> finish.run());
        second.setOnEditorActionListener((v, action, event) -> {
            finish.run();
            return true;
        });
        box.addView(pinText("There is no PIN recovery. Your keycard is the way back to you; the PIN only guards this phone.", 14, getColor(R.color.muted), 24));
        showKeyboard(first);
    }

    /** First-run onboarding is the whole app door, not one pane with a
     * native escape hatch under it. The page sets this only while it knows
     * no person exists; an existing identity always re-enables the shell. */
    void setOnboardingLocked(boolean locked) {
        ui.post(() -> {
            onboardingLocked = locked;
            if (bottomBar != null) bottomBar.setVisibility(locked ? View.GONE : View.VISIBLE);
            if (!locked) maybeOpenKeypad();
        });
    }

    /** JS bridge entry: open the native setup sheet. The answer is only a
     * state string; the PIN itself never crosses the JavaScript boundary. */
    String pinSetup() {
        ui.post(this::showPinSetup);
        return "showing";
    }

    /** AES-GCM byte encryption for JavaScript callers that explicitly ask
     * for it. Kept narrow: secrets and shell files, never arbitrary page UI. */
    String pinCrypt(String json) {
        try {
            JSONObject o = new JSONObject(json);
            byte[] bytes = android.util.Base64.decode(o.optString("b64"), android.util.Base64.NO_WRAP);
            byte[] out;
            if ("seal".equals(o.optString("op"))) out = pinLock.sealStore(bytes);
            else if ("open".equals(o.optString("op"))) out = pinLock.openStore(bytes);
            else return "{\"err\":\"unknown op\"}";
            return "{\"ok\":\"" + android.util.Base64.encodeToString(out, android.util.Base64.NO_WRAP) + "\"}";
        } catch (Exception e) {
            return "{\"err\":" + JSONObject.quote(e.getMessage() == null ? "locked" : e.getMessage()) + "}";
        }
    }

    /** A WebView configured the one way Nina uses it. This is a method,
     * not onCreate inline code, because a dead renderer's view must be
     * swapped for a live one without losing the native shell around it:
     * the bottom bar, the dialer, the capture panel, the journal and a
     * recording in flight all survive a renderer death. */
    private WebView buildWebView() {
        WebView w = new WebView(this) {
            private boolean pen;
            @Override public boolean onTouchEvent(android.view.MotionEvent event) {
                int action = event.getActionMasked();
                if (action == android.view.MotionEvent.ACTION_DOWN) {
                    pen = event.getToolType(0) == android.view.MotionEvent.TOOL_TYPE_STYLUS;
                    if (pen && getParent() != null) getParent().requestDisallowInterceptTouchEvent(true);
                }
                boolean handled = super.onTouchEvent(event);
                if (action == android.view.MotionEvent.ACTION_UP || action == android.view.MotionEvent.ACTION_CANCEL) pen = false;
                return handled;
            }
            @Override public boolean performLongClick() { return pen || super.performLongClick(); }
        };
        w.setOverScrollMode(View.OVER_SCROLL_NEVER);
        androidHost.install(w);
        // The theme ground until the page paints: no white flash at night,
        // no black flash by day.
        w.setBackgroundColor(getColor(R.color.bg));
        WebSettings s = w.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setDatabaseEnabled(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setTextZoom(100);
        s.setGeolocationEnabled(true);
        s.setUserAgentString(s.getUserAgentString() + " NinaAndroid/" + BuildConfig.VERSION_NAME);
        w.addJavascriptInterface(new Bridge(voice, sensors), "NinaNative");
        w.setWebViewClient(new Client());
        w.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onConsoleMessage(ConsoleMessage m) {
                if (BuildConfig.DEBUG) Native.log("js " + m.messageLevel() + " "
                    + m.message().replaceAll("([?&]token=)[^&\\s]+", "$1…") + ":" + m.lineNumber());
                return true;
            }

            @Override
            public void onPermissionRequest(PermissionRequest request) {
                requestWebCapture(request);
            }

            @Override
            public void onPermissionRequestCanceled(PermissionRequest request) {
                if (pendingWebCapture == request) pendingWebCapture = null;
            }

            /** The WebView's own geolocation API is usable only when the
             * native app already holds location permission and answers this
             * callback. This is the small foreground path; continuous trip
             * detection still belongs in a foreground service. */
            @Override
            public void onGeolocationPermissionsShowPrompt(String origin, GeolocationPermissions.Callback callback) {
                if (locationPermission()) {
                    callback.invoke(origin, true, false);
                    return;
                }
                if (pendingGeoCallback != null) pendingGeoCallback.invoke(pendingGeoOrigin, false, false);
                pendingGeoCallback = callback;
                pendingGeoOrigin = origin;
                requestSensorPermissions();
            }
        });
        return w;
    }

    /** The system killed or crashed the WebView's renderer. The dead
     * view is useless forever: it leaves the hierarchy, is destroyed,
     * and a fresh WebView opens the page again in the same slot. IndexedDB
     * is app storage, not renderer state, so the person's keys and pages
     * are exactly where they were. What is lost is only what the dead
     * renderer held — the flush already happened on every pause, and the
     * voice journal never lived in the renderer at all. */
    private long rendererSwapMs;

    private void swapWebView(WebView dead) {
        if (dead == null) return;
        androidHost.calls.close();
        dialer.refreshStandby();
        if (webHolder != null) webHolder.removeView(dead);
        else rootLayout.removeView(dead);
        dead.destroy();
        if (web == dead) web = null;
        long now = System.currentTimeMillis();
        if (now - rendererSwapMs < 20000) {
            // A page that crashes the renderer would crash the fresh one
            // too: twice in 20 s is a loop, not an accident. The shell
            // stays up without a page rather than spinning the phone hot;
            // leaving and re-entering the app resets the budget.
            Native.log("webview renderer died again within 20 s; not reloading");
            return;
        }
        rendererSwapMs = now;
        WebView fresh = buildWebView();
        webHolder.addView(fresh, new FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        web = fresh;
        fresh.setVisibility(webShown() ? View.VISIBLE : View.GONE);
        if (pinLock != null && pinLock.isSet() && !pinLock.unlocked()) {
            // Renderer replacement must not become a PIN bypass: a locked
            // shell gets no fresh origin process until unlock, and unlock
            // starts this replacement through the normal gate.
            webStarted = false;
            showPinUnlock();
        } else {
            webStarted = true;
            fresh.loadUrl(webLaunchUrl());
        }
    }

    /** Bottom navigation: Capture, Pages and Phone. Glasses is a
     * contextual fourth target only after the bridge has seen a device. */
    private LinearLayout bottomNav() {
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setGravity(android.view.Gravity.CENTER);
        bar.setBackgroundColor(getColor(R.color.bg));
        voiceButton = navButton("capture", "● Capture", "Capture tab");
        voiceButton.setTextColor(CapturePanel.RED);
        bar.addView(voiceButton);
        navButtons.put("capture", voiceButton);
        String[][] items = {
            {"pages", "Pages", "Pages tab"},
            {"phone", "Phone", "Phone tab"},
        };
        for (String[] item : items) {
            Button b = navButton(item[0], item[1], item[2]);
            bar.addView(b);
            navButtons.put(item[0], b);
        }
        Button glasses = navButton("glasses", "Glasses", "Glasses bridge");
        glasses.setVisibility(View.GONE);
        bar.addView(glasses);
        navButtons.put("glasses", glasses);
        updateGlassesVisibility();
        return bar;
    }

    /** Phone's own row: two Nina communication surfaces and the desk keypad. */
    private LinearLayout phoneTabs() {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(android.view.Gravity.CENTER);
        row.setBackgroundColor(getColor(R.color.bg));
        String[][] items = {
            {"messages", "Messages", "Messages surface"},
            {"voicemail", "Voicemail", "Voicemail surface"},
            {"keypad", "Keypad", "Phone keypad"},
        };
        for (String[] item : items) {
            Button b = navButton(item[0], item[1], item[2]);
            b.setTextSize(13);
            b.setOnClickListener((v) -> showPhoneSurface(item[0]));
            row.addView(b);
            phoneButtons.put(item[0], b);
        }
        markPhoneSurface();
        return row;
    }

    private Button navButton(String key, String label, String description) {
        Button b = new Button(this);
        b.setText(label);
        b.setContentDescription(description);
        b.setAllCaps(false);
        b.setMinWidth(0);
        b.setMinHeight(0);
        b.setPadding(0, 0, 0, 0);
        b.setTextSize(15);
        b.setTextColor(getColor(R.color.muted));
        b.setMinHeight(dp(48));
        b.setStateListAnimator(null);
        tabLook(b, false);
        b.setLayoutParams(new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f));
        b.setOnClickListener((v) -> {
            if ("capture".equals(key) || "phone".equals(key)) showNativeTab(key);
            else if ("glasses".equals(key)) startActivity(new android.content.Intent(this, family.nina.glassesbridge.MainActivity.class));
            else { showNativeTab(""); sendView(key); }
        });
        return b;
    }

    /** Phone and Capture swap the WebView for native or hub surfaces; all stay alive. */
    private void showNativeTab(String tab) {
        nativeTab = tab;
        boolean phone = "phone".equals(tab);
        boolean cap = "capture".equals(tab);
        if (phoneTabs != null) phoneTabs.setVisibility(phone ? View.VISIBLE : View.GONE);
        if (capture != null) capture.view().setVisibility(cap ? View.VISIBLE : View.GONE);
        if (phone) showPhoneSurface(phoneSurface);
        else {
            if (dialer != null) dialer.view().setVisibility(View.GONE);
            if (web != null) web.setVisibility(tab.isEmpty() ? View.VISIBLE : View.GONE);
            sendPhoneSurface("");
        }
        if (cap && voice != null) capture.onState(voice.stateJson());
        markNativeTabs();
    }

    private boolean webShown() {
        return nativeTab.isEmpty() || ("phone".equals(nativeTab) && !"keypad".equals(phoneSurface));
    }

    private void showPhoneSurface(String surface) {
        phoneSurface = surface;
        boolean phone = "phone".equals(nativeTab);
        boolean keypad = "keypad".equals(surface);
        if (dialer != null) dialer.view().setVisibility(phone && keypad ? View.VISIBLE : View.GONE);
        if (web != null) web.setVisibility(webShown() ? View.VISIBLE : View.GONE);
        sendPhoneSurface(phone && !keypad ? surface : "");
        markPhoneSurface();
    }

    private void sendPhoneSurface(String surface) {
        if (web == null) return;
        web.evaluateJavascript("window.__ninaPhoneSurface&&window.__ninaPhoneSurface(" + jsString(surface) + ")", null);
    }

    private void markPhoneSurface() {
        int normal = getColor(R.color.muted);
        int active = getColor(R.color.mark);
        for (String key : phoneButtons.keySet()) {
            Button b = phoneButtons.get(key);
            if (b == null) continue;
            boolean on = key.equals(phoneSurface) && "phone".equals(nativeTab);
            b.setTextColor(on ? active : normal);
            b.setTypeface(b.getTypeface(), on ? Typeface.BOLD : Typeface.NORMAL);
            tabLook(b, on);
        }
    }

    private void markNativeTabs() {
        // Pages is the page itself: on whenever no native tab covers it.
        for (String key : new String[] {"phone", "pages"}) {
            Button b = navButtons.get(key);
            if (b == null) continue;
            boolean on = "pages".equals(key) ? nativeTab.isEmpty() : key.equals(nativeTab);
            b.setTextColor(on ? getColor(R.color.mark) : getColor(R.color.muted));
            b.setTypeface(b.getTypeface(), on ? Typeface.BOLD : Typeface.NORMAL);
            tabLook(b, on);
        }
        if (voiceButton != null) {
            boolean on = "capture".equals(nativeTab);
            voiceButton.setTypeface(voiceButton.getTypeface(), on ? Typeface.BOLD : Typeface.NORMAL);
            tabLook(voiceButton, on);
        }
    }

    /** A tab's touch target: a Redbud ripple, and for the selected tab a
     * soft accent pill behind the label. */
    private void tabLook(Button b, boolean on) {
        int mark = getColor(R.color.mark);
        android.graphics.drawable.Drawable pill = on
            ? new android.graphics.drawable.InsetDrawable(Look.rounded(Look.alpha(mark, 30), dp(18)), dp(10), dp(8), dp(10), dp(8))
            : null;
        b.setBackground(Look.ripple(mark, pill, dp(18)));
    }

    /** The product name for this flavor: Nina or Vannevar. */
    private String brand() {
        return getString(R.string.app_name);
    }

    private boolean notifyAfterCallMic;

    private void placeCall(String number) {
        if (!deviceGrant(this).allowsNetwork()) return;
        if ("0".equals(number)) {
            showNativeTab("");
            sendView("operator");
            return;
        }
        if (!micPermission()) {
            notifyAfterCallMic = true;
            requestMicPermission();
        } else {
            askNotifications();
        }
        if (!PhoneDesk.place(this, number)) {
            if (dialer != null) dialer.onState("{\"state\":\"failed\"}");
        }
    }

    /** Android 13+: a ring's notification needs the runtime grant. */
    private void askNotifications() {
        if (android.os.Build.VERSION.SDK_INT < 33) return;
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == android.content.pm.PackageManager.PERMISSION_GRANTED) return;
        SharedPreferences p = getSharedPreferences("nina", MODE_PRIVATE);
        if (p.getBoolean("asked.notifications", false)) return;
        p.edit().putBoolean("asked.notifications", true).apply();
        requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, 77);
    }

    private void endCall() {
        NinaConnectionService.NinaConnection c = NinaConnectionService.live;
        if (c != null) c.end(android.telecom.DisconnectCause.LOCAL);
    }

    /** Call state → the keypad's status line and the page's __ninaPhoneEvent. */
    private void phoneState(String json) {
        ui.post(() -> {
            if (dialer != null) dialer.onState(json);
            if (web != null) web.evaluateJavascript("window.__ninaPhoneEvent&&window.__ninaPhoneEvent(" + json + ")", null);
        });
    }

    /** The page can dial the same desk the keypad does. */
    void phoneCall(String number) {
        ui.post(() -> placeCall(number));
    }

    void phoneEnd() {
        ui.post(this::endCall);
    }

    void phoneAnswer() {
        ui.post(() -> {
            NinaConnectionService.NinaConnection c = NinaConnectionService.live;
            if (c != null && c.getState() == android.telecom.Connection.STATE_RINGING) c.onAnswer();
        });
    }

    private void sendView(String view) {
        if (web == null) return;
        String js = "(async()=>window.__ninaView?JSON.stringify(await window.__ninaView(" + jsString(view) + ")):'')()";
        web.evaluateJavascript(js, r -> updateNavState(unjs(r)));
    }

    // r[impl host.android.lean-standby]
    private void pollNav() {
        if (!alive || !shown) return;
        if (web != null) {
            web.evaluateJavascript("(window.__ninaViewState?JSON.stringify(window.__ninaViewState()):'')", r -> updateNavState(unjs(r)));
        }
        updateGlassesVisibility();
        ui.postDelayed(this::pollNav, 1000);
    }

    private void updateNavState(String json) {
        if (json == null || json.isEmpty()) return;
        try {
            JSONObject o = new JSONObject(json);
            String view = o.optString("view");
            boolean pageMenu = o.optBoolean("pageMenu");
            int normal = getColor(R.color.fg);
            int active = getColor(R.color.mark);
            for (String key : navButtons.keySet()) {
                Button b = navButtons.get(key);
                if (b == null || "capture".equals(key)) continue;
                boolean on = "pages".equals(key) ? nativeTab.isEmpty()
                    : "phone".equals(key) ? "phone".equals(nativeTab) : key.equals(view) && nativeTab.isEmpty();
                b.setTextColor(on ? active : normal);
                b.setTypeface(b.getTypeface(), on ? Typeface.BOLD : Typeface.NORMAL);
            }
        } catch (Exception e) {
            Native.log("nav state: " + e);
        }
    }

    private void updateGlassesVisibility() {
        Button g = navButtons.get("glasses");
        if (g == null || prefs == null) return;
        boolean present = prefs.getBoolean("glasses.present", false) || prefs.getBoolean("glasses.connected", false);
        g.setVisibility(present ? View.VISIBLE : View.GONE);
    }

    private void voiceState(String json) {
        ui.post(() -> {
            updateVoiceButton(json);
            if (capture != null) capture.onState(json);
            if (web != null) web.evaluateJavascript("window.__ninaVoiceEvent&&window.__ninaVoiceEvent(" + json + ")", null);
        });
    }

    private void updateVoiceButton(String json) {
        if (voiceButton == null) return;
        try {
            JSONObject o = new JSONObject(json);
            String state = o.optString("state");
            boolean rec = "recording".equals(state);
            boolean busy = rec || "processing".equals(state) || "stopping".equals(state);
            int pending = o.optInt("pending", 0);
            voiceButton.setText(rec ? "■ Rec" : busy ? "…" : pending > 0 ? "● Capture ·" + pending : "● Capture");
            voiceButton.setTextColor(CapturePanel.RED);
        } catch (Exception e) {
            Native.log("voice state: " + e);
        }
    }

    /**
     * The capture outbox: hand every due journal entry to the page. The
     * page inserts it into quick-notes under its key, saves, and calls
     * NinaNative.voiceAck; only then does the entry leave the journal.
     * An entry the page took but never acknowledged is handed again
     * after a backoff (2 s doubling to a minute), and the key makes the
     * repeat answer the first card. Until the page's hook exists (the
     * page is still booting) nothing counts as an attempt.
     */
    void kickOutbox() {
        if (!alive || web == null || outboxBusy) return;
        java.util.List<VoiceJournal.Entry> due = voiceJournal.due(System.currentTimeMillis());
        if (due.isEmpty()) return;
        outboxBusy = true;
        handOne(due, 0);
    }

    private void handOne(java.util.List<VoiceJournal.Entry> due, int i) {
        if (i >= due.size() || !alive || web == null) {
            outboxBusy = false;
            return;
        }
        VoiceJournal.Entry e = due.get(i);
        String payload;
        try {
            JSONObject o = new JSONObject();
            o.put("kind", "android-voice");
            o.put("key", e.key);
            o.put("page", e.page);
            o.put("createdMs", e.createdMs);
            o.put("transcript", e.transcript);
            o.put("transcriptPartial", e.partial);
            o.put("engine", e.engine);
            o.put("note", e.note);
            o.put("durationMs", e.durationMs);
            o.put("attempt", e.attempts + 1);
            if (!e.audio.isEmpty()) {
                JSONObject audio = new JSONObject();
                audio.put("type", "audio/mp4");
                audio.put("url", "/voice-outbox/" + e.audio);
                o.put("audio", audio);
                o.put("bytes", voiceJournal.audioFile(e.key).length());
            }
            if (!e.attachments.isEmpty()) {
                org.json.JSONArray files = new org.json.JSONArray();
                for (VoiceJournal.Attachment a : e.attachments) {
                    JSONObject f = new JSONObject();
                    f.put("url", "/voice-outbox/" + a.file);
                    f.put("type", a.mime);
                    f.put("name", a.name);
                    f.put("bytes", a.bytes);
                    files.put(f);
                }
                o.put("attachments", files);
            }
            payload = o.toString();
        } catch (org.json.JSONException ex) {
            Native.log("voice outbox json " + e.key + ": " + ex);
            handOne(due, i + 1);
            return;
        }
        web.evaluateJavascript("window.__ninaShare?(window.__ninaShare(" + payload + "),true):false", r -> {
            if ("true".equals(r)) {
                try {
                    voiceJournal.handed(e.key, System.currentTimeMillis());
                } catch (Exception ex) {
                    Native.log("voice outbox handed " + e.key + ": " + ex);
                }
                handOne(due, i + 1);
            } else {
                outboxBusy = false; // the page is not up yet; the tick retries
            }
        });
    }

    /** While anything is queued, look for due entries every two seconds. */
    private void outboxTick() {
        if (!alive || !shown) return;
        try {
            if (voiceJournal.pending() > 0) kickOutbox();
        } catch (Exception e) {
            Native.log("voice outbox tick: " + e);
        }
        ui.postDelayed(this::outboxTick, 2000);
    }

    /** The page saved the card(s) for `key`. */
    String voiceAck(String key, String receipt) {
        boolean had = false;
        try {
            had = voiceJournal.ack(key, receipt, System.currentTimeMillis());
            Native.log("voice capture acknowledged " + key + (had ? "" : " (repeat)") + " " + receipt);
        } catch (Exception e) {
            Native.log("voice ack " + key + ": " + e);
        }
        if (voice != null) voiceState(voice.stateJson());
        return had ? "acked" : "unknown";
    }

    private static String unjs(String r) {
        if (r == null || "null".equals(r)) return "";
        try {
            Object v = new JSONTokener(r).nextValue();
            return v == JSONObject.NULL ? "" : String.valueOf(v);
        } catch (Exception e) {
            return r;
        }
    }

    boolean hasPermission(String permission) {
        return checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED;
    }

    boolean locationPermission() {
        return hasPermission(Manifest.permission.ACCESS_FINE_LOCATION) || hasPermission(Manifest.permission.ACCESS_COARSE_LOCATION);
    }

    void requestSensorPermissions() {
        ArrayList<String> want = new ArrayList<>();
        want.add(Manifest.permission.ACCESS_COARSE_LOCATION);
        want.add(Manifest.permission.ACCESS_FINE_LOCATION);
        if (Build.VERSION.SDK_INT >= 31) {
            want.add(Manifest.permission.BLUETOOTH_SCAN);
            want.add(Manifest.permission.BLUETOOTH_CONNECT);
        }
        requestPermissions(want.toArray(new String[0]), SENSOR_REQUEST);
    }

    boolean micPermission() {
        return checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED;
    }

    void requestMicPermission() {
        if (requestingMic) return;
        requestingMic = true;
        requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO}, MIC_REQUEST);
    }

    private String webCapturePermission(PermissionRequest request, String resource) {
        if (!trusted(request.getOrigin())) return null;
        if (PermissionRequest.RESOURCE_VIDEO_CAPTURE.equals(resource)) return Manifest.permission.CAMERA;
        if (PermissionRequest.RESOURCE_AUDIO_CAPTURE.equals(resource)) return Manifest.permission.RECORD_AUDIO;
        return null;
    }

    private void requestWebCapture(PermissionRequest request) {
        requestWebCapture(request, false);
    }

    private void requestWebCapture(PermissionRequest request, boolean micAlreadyAsked) {
        ArrayList<String> missing = new ArrayList<>();
        for (String resource : request.getResources()) {
            String permission = webCapturePermission(request, resource);
            if (permission != null && !hasPermission(permission)
                    && !(micAlreadyAsked && Manifest.permission.RECORD_AUDIO.equals(permission))) missing.add(permission);
        }
        if (missing.isEmpty()) {
            grantWebCapture(request);
        } else if (pendingWebCapture != null || requestingWebCapture) {
            request.deny();
        } else {
            pendingWebCapture = request;
            // The native keypad can already be asking for the mic when the page joins.
            if (requestingMic) return;
            requestingWebCapture = true;
            requestPermissions(missing.toArray(new String[0]), WEB_CAPTURE_REQUEST);
        }
    }

    private void grantWebCapture(PermissionRequest request) {
        ArrayList<String> resources = new ArrayList<>();
        for (String resource : request.getResources()) {
            String permission = webCapturePermission(request, resource);
            if (permission != null && hasPermission(permission)) resources.add(resource);
        }
        if (resources.isEmpty()) request.deny();
        else request.grant(resources.toArray(new String[0]));
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == 752 && androidHost != null) {
            if (hasPermission(Manifest.permission.POST_NOTIFICATIONS)) operatorStandby(true);
            else dialer.refreshStandby();
            return;
        }
        if (requestCode == MIC_REQUEST) {
            requestingMic = false;
            if (notifyAfterCallMic) {
                notifyAfterCallMic = false;
                if (micPermission()) askNotifications();
            }
            if (voice != null) voice.permissionResult(micPermission());
        }
        if (requestCode == WEB_CAPTURE_REQUEST || (requestCode == MIC_REQUEST && !requestingWebCapture)) {
            requestingWebCapture = false;
            PermissionRequest request = pendingWebCapture;
            pendingWebCapture = null;
            if (request != null) {
                if (requestCode == MIC_REQUEST) requestWebCapture(request, true);
                else grantWebCapture(request);
            }
        }
        if (requestCode == SENSOR_REQUEST && pendingGeoCallback != null) {
            GeolocationPermissions.Callback cb = pendingGeoCallback;
            String origin = pendingGeoOrigin;
            pendingGeoCallback = null;
            pendingGeoOrigin = "";
            cb.invoke(origin, locationPermission(), false);
        }
    }

    private static int dp(int v) {
        return (int) (v * android.content.res.Resources.getSystem().getDisplayMetrics().density);
    }

    /**
     * Answers from the Rust core go to the page in batches, on the UI thread.
     * The wait is long: the core wakes it when data arrives. In the
     * background the CPU may sleep between two batches, so each batch holds
     * a short wakelock while the page handles it (a ring, a call signal).
     */
    // r[impl host.android.lean-standby]
    private void pump() {
        while (alive) {
            String batch = Native.next(60000);
            if (batch == null) continue;
            if (!shown) holdForData();
            final String js = "window.__ninaNative&&window.__ninaNative.reply(" + batch + ")";
            ui.post(() -> {
                if (web != null) web.evaluateJavascript(js, null);
            });
        }
    }

    /**
     * Edge to edge: the page sits inside the system bars, and the
     * keyboard pushes its bottom up, so the visual viewport shrinks and
     * the editor stays in view.
     */
    private void fitInsets(View root) {
        if (Build.VERSION.SDK_INT < 30) return; // adjustResize and the default fit do it
        getWindow().setDecorFitsSystemWindows(false);
        root.setOnApplyWindowInsetsListener((v, in) -> {
            android.graphics.Insets bars = in.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            android.graphics.Insets ime = in.getInsets(WindowInsets.Type.ime());
            v.setPadding(bars.left, bars.top, bars.right, Math.max(bars.bottom, ime.bottom));
            return WindowInsets.CONSUMED;
        });
    }

    /**
     * Back asks the page first (`window.__ninaBack()` may close a sheet and
     * answer true), then walks the page's history (hash navigation), then
     * sends the app to the background without finishing it.
     */
    private void backButton() {
        if (Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::goBack);
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        goBack();
    }

    private void goBack() {
        if ("capture".equals(nativeTab) || "phone".equals(nativeTab)) {
            showNativeTab("");
            return;
        }
        if (web == null) {
            moveTaskToBack(true);
            return;
        }
        web.evaluateJavascript("(function(){try{return !!(window.__ninaBack&&window.__ninaBack())}catch(e){return false}})()", r -> {
            if ("true".equals(r)) return;
            if (web.canGoBack()) web.goBack();
            else moveTaskToBack(true);
        });
    }

    /**
     * Going to the background: the page saves now. `pagehide` runs the
     * app's flush (every held page's write transaction opens at once), and
     * a frozen process cannot finish a 400 ms debounce.
     */
    private void holdForData() {
        if (dataWake == null) {
            dataWake = getSystemService(PowerManager.class).newWakeLock(
                PowerManager.PARTIAL_WAKE_LOCK, getPackageName() + ":data");
            dataWake.setReferenceCounted(false);
        }
        dataWake.acquire(DATA_WAKE_MS);
    }

    /** How long the page may take to handle data from the core while the app is in the background. */
    static final long DATA_WAKE_MS = 5000;

    @Override
    protected void onStart() {
        super.onStart();
        boolean was = shown;
        shown = true;
        if (!was && alive) {
            ui.post(this::pollNav);
            ui.post(this::outboxTick);
        }
        Native.lean(false);
        if (web != null) web.evaluateJavascript("window.dispatchEvent(new Event('nina-foreground'))", null);
    }

    @Override
    protected void onPause() {
        if (privateDrawing != null) privateDrawing.finishStroke();
        if (web != null) {
            web.evaluateJavascript("window.dispatchEvent(new Event('pagehide'))", null);
            // A live Nina call is the page's: its microphone and playout
            // must keep running while the call UI or another app is on top.
            if (NinaConnectionService.live == null && !OperatorCalls.state.standby) web.onPause();
        }
        super.onPause();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (privateDrawing != null) return;
        if (pinLock != null && pinLock.isSet() && pinLock.unlocked() && backgroundedAt > 0
                && System.currentTimeMillis() - backgroundedAt > PinLock.BACKGROUND_GRACE_MS) {
            pinLock.lock();
        }
        backgroundedAt = 0;
        if (pinLock != null && pinLock.isSet() && !pinLock.unlocked() && pinOverlay == null) showPinUnlock();
        if (web != null) web.onResume();
        if (androidHost != null) androidHost.calls.resume();
        if (voiceJournal != null) ui.postDelayed(this::kickOutbox, 300);
    }

    /**
     * Leaving the app ends a capture and queues it. Without a foreground
     * service Android takes the microphone from a background app, so a
     * capture that kept running would record silence; stopping keeps
     * every word heard so far and sends them.
     */
    @Override
    protected void onStop() {
        backgroundedAt = System.currentTimeMillis();
        shown = false;
        if (web != null) web.evaluateJavascript("window.dispatchEvent(new Event('nina-background'))", null);
        if (NinaConnectionService.live == null && (androidHost == null || !androidHost.calls.ringing())) Native.lean(true);
        if (voice != null) {
            try {
                if (new JSONObject(voice.stateJson()).optBoolean("recording")) voice.stop();
            } catch (Exception e) {
                Native.log("voice stop on leave: " + e);
            }
        }
        super.onStop();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        if (!deviceGrant(this).allowsNetwork()) return;
        setIntent(intent);
        androidHost.calls.intent(intent);
        androidHost.view(intent);
        if ("content".equals(intent.getScheme()) || "answer".equals(intent.getStringExtra(OperatorCalls.ACTION))) showNativeTab("");
        launchKeypad = false;
        rememberLibrary(intent, getSharedPreferences("nina", MODE_PRIVATE));
        String frag = fragmentOf(intent);
        if (!frag.isEmpty() && web != null) {
            showNativeTab("");
            web.evaluateJavascript("location.hash=" + jsString(frag.substring(1)), null);
        }
        handleShare(intent);
        handlePhoneIntent(intent);
    }

    /** The ring notification's actions (NinaConnectionService.showRing). */
    private void handlePhoneIntent(Intent intent) {
        if (!deviceGrant(this).allowsNetwork()) return;
        String what = intent == null ? null : intent.getStringExtra(RingActions.ACTION_EXTRA);
        if (what == null) return;
        String token = intent.getStringExtra(RingActions.TOKEN_EXTRA);
        intent.removeExtra(RingActions.ACTION_EXTRA);
        intent.removeExtra(RingActions.TOKEN_EXTRA);
        NinaConnectionService.NinaConnection c = NinaConnectionService.live;
        if (c == null || c.getState() != android.telecom.Connection.STATE_RINGING) return;
        RingActions.Command command = c.ringActions.authenticate(what, token);
        if (command == RingActions.Command.ANSWER) c.onAnswer();
        if (command == RingActions.Command.DECLINE) c.onReject();
    }

    @Override
    protected void onDestroy() {
        if (androidHost != null) androidHost.close();
        alive = false;
        if (web != null) {
            web.destroy();
            web = null;
        }
        super.onDestroy();
    }

    /**
     * ACTION_SEND intake, any type. A share is a capture like a dictated
     * one: its text and files go into the journal first (copied out of
     * the content URIs, whose grants do not outlive this intent), then
     * the outbox files them in quick-notes and the page acknowledges.
     * The Capture tab opens so the person sees it land.
     */
    private void handleShare(Intent intent) {
        if (intent == null || !deviceGrant(this).allowsNetwork()) return;
        final String action = intent.getAction();
        final boolean multi = Intent.ACTION_SEND_MULTIPLE.equals(action);
        if (!Intent.ACTION_SEND.equals(action) && !multi) return;
        showNativeTab("capture");
        ArrayList<Uri> uris = new ArrayList<>();
        if (multi) {
            ArrayList<Uri> got = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
            if (got != null) uris.addAll(got);
        } else {
            Uri one = intent.getParcelableExtra(Intent.EXTRA_STREAM);
            if (one != null) uris.add(one);
        }
        if (uris.isEmpty() && intent.getClipData() != null) {
            android.content.ClipData clip = intent.getClipData();
            for (int i = 0; i < clip.getItemCount(); i++) if (clip.getItemAt(i).getUri() != null) uris.add(clip.getItemAt(i).getUri());
        }
        String subject = intent.getStringExtra(Intent.EXTRA_SUBJECT);
        CharSequence body = intent.getCharSequenceExtra(Intent.EXTRA_TEXT);
        String text = joinText(subject, body == null ? null : body.toString());
        // A Nina ticket shared from Chrome (a pairing or keycard link) is
        // a key, not a note: open it, never file it in a synced page.
        String ticket = uris.isEmpty() ? Links.ticketFragment(text) : null;
        if (ticket != null) {
            showNativeTab("");
            if (web != null) web.evaluateJavascript("location.hash=" + jsString(ticket.substring(1)), null);
            Native.log("share was a Nina ticket link: opened, not filed");
            return;
        }
        fileCapture(text, uris, intent.getType(), "share");
    }

    /** The Capture tab's Attach: the system picker, any type, several at once. */
    void pickAttachments() {
        Intent pick = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        pick.addCategory(Intent.CATEGORY_OPENABLE);
        pick.setType("*/*");
        pick.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        try {
            startActivityForResult(pick, ATTACH_REQUEST);
        } catch (Exception e) {
            Native.log("attach picker: " + e);
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == AndroidHost.PICK && androidHost != null) {
            androidHost.picked(resultCode, data);
            return;
        }
        if (requestCode != ATTACH_REQUEST || resultCode != RESULT_OK || data == null) return;
        ArrayList<Uri> uris = new ArrayList<>();
        if (data.getClipData() != null) {
            for (int i = 0; i < data.getClipData().getItemCount(); i++) uris.add(data.getClipData().getItemAt(i).getUri());
        } else if (data.getData() != null) {
            uris.add(data.getData());
        }
        fileCapture("", uris, null, "attach");
    }

    /**
     * Copy each URI into the journal and queue one capture. While a
     * dictation is still recording the files join it; otherwise they are
     * a capture of their own. Copies run off the UI thread.
     */
    private void fileCapture(String text, java.util.List<Uri> uris, String fallbackMime, String source) {
        Thread t = new Thread(() -> {
            ArrayList<File> staged = new ArrayList<>();
            ArrayList<String> mimes = new ArrayList<>();
            ArrayList<String> names = new ArrayList<>();
            for (Uri uri : uris) {
                try (InputStream in = getContentResolver().openInputStream(uri)) {
                    if (in == null) continue;
                    String mime = getContentResolver().getType(uri);
                    if (mime == null || mime.isEmpty() || "*/*".equals(mime)) mime = fallbackMime != null && !fallbackMime.contains("*") ? fallbackMime : "application/octet-stream";
                    staged.add(voiceJournal.stage(in));
                    mimes.add(mime);
                    names.add(displayName(uri));
                } catch (Exception e) {
                    Native.log("capture file " + uri + " failed: " + e);
                }
            }
            try {
                // Only Attach joins a dictation in progress; a share from
                // another app is a capture of its own.
                String key = voice == null || !"attach".equals(source) ? "" : voice.currentKey();
                int joined = 0;
                if (!key.isEmpty()) {
                    while (joined < staged.size() && voiceJournal.attach(key, staged.get(joined), mimes.get(joined), names.get(joined))) joined++;
                }
                staged.subList(0, joined).clear();
                mimes.subList(0, joined).clear();
                names.subList(0, joined).clear();
                if (joined == 0 || !staged.isEmpty()) {
                    VoiceJournal.Entry e = voiceJournal.capture(System.currentTimeMillis(), text, staged, mimes, names, source);
                    if (e != null) Native.log(source + " capture queued " + e.key + " files=" + e.attachments.size() + " words=" + VoiceJournal.words(e.transcript));
                    else Native.log(source + " arrived with nothing Nina can read");
                } else {
                    Native.log(source + ": " + joined + " file(s) joined the recording " + key);
                }
            } catch (Exception e) {
                Native.log(source + " capture journal failed: " + e);
            }
            ui.post(() -> {
                if (voice != null) voiceState(voice.stateJson());
                kickOutbox();
            });
        }, "nina-capture-in");
        t.setDaemon(true);
        t.start();
    }

    private String displayName(Uri uri) {
        try (android.database.Cursor c = getContentResolver().query(uri, new String[]{android.provider.OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                String n = c.getString(0);
                if (n != null && !n.isEmpty()) return n;
            }
        } catch (Exception e) {
            Native.log("display name " + uri + ": " + e);
        }
        String last = uri.getLastPathSegment();
        return last == null ? "" : last;
    }

    private static String joinText(String subject, String body) {
        String a = subject == null ? "" : subject.trim();
        String b = body == null ? "" : body.trim();
        if (a.isEmpty()) return b;
        if (b.isEmpty() || b.startsWith(a)) return b.isEmpty() ? a : b;
        return a + "\n\n" + b;
    }

    /** `--es library <url>` picks the library.json for this and later launches. */
    private static void rememberLibrary(Intent intent, SharedPreferences prefs) {
        String lib = intent == null ? null : intent.getStringExtra("library");
        if (lib != null && !lib.isEmpty()) prefs.edit().putString("library", lib).apply();
    }

    /** `#/page` or `#t=ticket` from a brand link or an intent extra. */
    private static String fragmentOf(Intent intent) {
        if (intent == null) return "";
        Uri u = intent.getData();
        String hash = intent.getStringExtra("hash");
        if (hash != null || u == null) return Links.requestFragment(hash, null, null);
        return Links.route(u.getScheme(), u.getHost(), u.getEncodedPath(), u.getEncodedFragment());
    }

    private static String jsString(String s) {
        StringBuilder b = new StringBuilder("\"");
        for (char c : s.toCharArray()) {
            if (c == '"' || c == '\\') b.append('\\').append(c);
            else if (c < 0x20 || c == 0x2028 || c == 0x2029) b.append(String.format("\\u%04x", (int) c));
            else b.append(c);
        }
        return b.append('"').toString();
    }

    static boolean isEmulator() {
        return Build.HARDWARE.contains("ranchu") || Build.HARDWARE.contains("goldfish")
            || Build.FINGERPRINT.contains("generic") || Build.PRODUCT.contains("sdk");
    }

    /** What the page reaches as `window.NinaNative`. */
    private final class Bridge {
        private final VoiceCapture voice;
        private final TripSensors sensors;

        Bridge(VoiceCapture voice, TripSensors sensors) {
            this.voice = voice;
            this.sensors = sensors;
        }
        @JavascriptInterface
        public void call(String msg) {
            if (!deviceGrant(MainActivity.this).allowsNetwork()) return;
            Native.call(msg);
        }

        @JavascriptInterface
        public String callSync(String msg) {
            if (!deviceGrant(MainActivity.this).allowsNetwork()) return "{\"err\":\"private drawing\"}";
            return Native.callSync(msg);
        }

        @JavascriptInterface
        public String voiceToggle() {
            return voice.toggle();
        }

        @JavascriptInterface
        public String voiceStop() {
            voice.stop();
            return voice.stateJson();
        }

        @JavascriptInterface
        public String voiceState() {
            return voice.stateJson();
        }

        /** Hide or restore native navigation while first-run onboarding owns the door. */
        @JavascriptInterface
        public void onboardingLock(boolean locked) {
            MainActivity.this.setOnboardingLocked(locked);
        }

        @JavascriptInterface
        public void guardianDrawing() {
            ui.post(() -> guardianPrompt(true));
        }

        @JavascriptInterface
        public void guardianConfigure() {
            ui.post(MainActivity.this::configureGuardian);
        }

        /** The PIN gate's state: booleans only, never the PIN. */
        @JavascriptInterface
        public String pinStatus() {
            return pinLock.statusJson();
        }

        /** First-run PIN setup. The native sheet owns the PIN end to end. */
        @JavascriptInterface
        public String pinSetup() {
            return MainActivity.this.pinSetup();
        }

        /** Explicit byte encryption under the unlocked phone-local key. */
        @JavascriptInterface
        public String pinCrypt(String json) {
            return MainActivity.this.pinCrypt(json);
        }

        /** The page saved capture `key` in quick-notes; `receipt` names its cards. */
        @JavascriptInterface
        public String voiceAck(String key, String receipt) {
            return MainActivity.this.voiceAck(key, receipt);
        }

        /** Queued captures, oldest first: metadata only, no transcript text. */
        @JavascriptInterface
        public String voiceOutbox() {
            try {
                org.json.JSONArray a = new org.json.JSONArray();
                for (VoiceJournal.Entry e : voiceJournal.all()) {
                    JSONObject o = new JSONObject();
                    o.put("key", e.key);
                    o.put("state", e.state);
                    o.put("attempts", e.attempts);
                    o.put("words", VoiceJournal.words(e.transcript));
                    o.put("audio", !e.audio.isEmpty());
                    o.put("files", e.attachments.size());
                    o.put("createdMs", e.createdMs);
                    a.put(o);
                }
                return a.toString();
            } catch (org.json.JSONException e) {
                return "[]";
            }
        }

        /** Mileage sensing spike: a JSON capability/permission probe. */
        @JavascriptInterface
        public String sensorProbe() {
            return sensors.probe();
        }

        /** Ask for foreground location and nearby-device permissions. */
        @JavascriptInterface
        public String sensorPermissions() {
            sensors.askPermissions();
            return sensors.probe();
        }

        /** The phone desk: state, dial, answer, hang up. */
        @JavascriptInterface
        public String phoneState() {
            return PhoneDesk.stateJson();
        }

        @JavascriptInterface
        public String phoneCall(String number) {
            MainActivity.this.phoneCall(number);
            return PhoneDesk.stateJson();
        }

        @JavascriptInterface
        public String phoneAnswer() {
            MainActivity.this.phoneAnswer();
            return PhoneDesk.stateJson();
        }

        @JavascriptInterface
        public String phoneEnd() {
            MainActivity.this.phoneEnd();
            return PhoneDesk.stateJson();
        }

        /** The page's dial plan routes this number: the leg waits for
         *  the far side and leaves the microphone to the page. */
        @JavascriptInterface
        public String phoneRoute(String number) {
            PhoneDesk.route(number == null ? "" : number);
            return PhoneDesk.stateJson();
        }

        /** The far side joined the page's call: the routed leg is active. */
        @JavascriptInterface
        public String phoneConnected() {
            ui.post(PhoneDesk::connected);
            return PhoneDesk.stateJson();
        }

        /** A Nina ring reached the page: ring the system call UI. */
        @JavascriptInterface
        public String phoneRing(String caller) {
            ui.post(() -> PhoneDesk.ring(MainActivity.this, caller == null ? "" : caller));
            return PhoneDesk.stateJson();
        }
    }

    private static boolean trusted(Uri u) {
        return "https".equals(u.getScheme()) && HOST.equals(u.getHost()) && (u.getPort() == -1 || u.getPort() == 443);
    }

    private final class Client extends WebViewClient {
        @Override
        public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest req) {
            Uri u = req.getUrl();
            if (!trusted(u)) return null;
            return assets.serve(u.getPath());
        }

        /** A link off the app's origin opens in the browser. */
        @Override
        public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest req) {
            Uri u = req.getUrl();
            if (trusted(u)) return false;
            if (!req.isForMainFrame() || !("https".equals(u.getScheme()) || "http".equals(u.getScheme()))) return true;
            try {
                startActivity(new Intent(Intent.ACTION_VIEW, u));
            } catch (Exception e) {
                Native.log("no app for " + u + ": " + e);
            }
            return true;
        }

        /** The renderer process died (killed for memory, or crashed).
         * Every WebView on it must answer true or Android kills the app
         * itself. The view is dead weight either way: drop it, destroy it,
         * and open a fresh one. */
        @Override
        public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail detail) {
            Native.log("webview renderer " + (detail.didCrash() ? "crashed" : "killed") + "; swapping in a fresh WebView");
            swapWebView(v);
            return true;
        }

        /** A reload starts a new page: the old page's endpoints go. */
        @Override
        public void onPageStarted(WebView v, String url, Bitmap icon) {
            Native.log("page start " + Native.callSync("{\"op\":\"reset\"}"));
        }
    }
}
