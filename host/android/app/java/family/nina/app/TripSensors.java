package family.nina.app;

import android.Manifest;
import android.bluetooth.BluetoothAdapter;
import android.bluetooth.BluetoothDevice;
import android.content.Context;
import android.content.pm.PackageManager;
import android.location.Location;
import android.location.LocationManager;
import android.os.Build;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.Set;

/**
 * The mileage sensor boundary's first spike. This class only answers
 * what the phone can sense now; it does not track trips. The page can
 * therefore test the riskiest platform facts directly: Android location
 * permission, WebView geolocation's native prerequisite, and Bluetooth's
 * native-only vehicle identity path.
 */
final class TripSensors {
    private final MainActivity activity;

    TripSensors(MainActivity activity) {
        this.activity = activity;
    }

    String probe() {
        try {
            JSONObject out = new JSONObject();
            out.put("kind", "android-sensor-probe");
            out.put("sdk", Build.VERSION.SDK_INT);

            boolean fine = activity.hasPermission(Manifest.permission.ACCESS_FINE_LOCATION);
            boolean coarse = activity.hasPermission(Manifest.permission.ACCESS_COARSE_LOCATION);
            JSONObject loc = new JSONObject();
            loc.put("finePermission", fine);
            loc.put("coarsePermission", coarse);
            loc.put("permission", fine || coarse);
            LocationManager lm = (LocationManager) activity.getSystemService(Context.LOCATION_SERVICE);
            boolean gps = false;
            boolean network = false;
            Location best = null;
            if (lm != null) {
                try {
                    gps = lm.isProviderEnabled(LocationManager.GPS_PROVIDER);
                } catch (Exception ignored) {}
                try {
                    network = lm.isProviderEnabled(LocationManager.NETWORK_PROVIDER);
                } catch (Exception ignored) {}
                if (fine || coarse) {
                    for (String provider : lm.getProviders(true)) {
                        try {
                            Location got = lm.getLastKnownLocation(provider);
                            if (got != null && (best == null || got.getTime() > best.getTime())) best = got;
                        } catch (SecurityException ignored) {
                        } catch (Exception ignored) {}
                    }
                }
            }
            loc.put("manager", lm != null);
            loc.put("gpsProvider", gps);
            loc.put("networkProvider", network);
            JSONObject fix = new JSONObject();
            fix.put("available", best != null);
            if (best != null) {
                fix.put("provider", best.getProvider() == null ? "" : best.getProvider());
                fix.put("ageMs", Math.max(0, System.currentTimeMillis() - best.getTime()));
                fix.put("latitude", best.getLatitude());
                fix.put("longitude", best.getLongitude());
                fix.put("accuracyM", best.hasAccuracy() ? best.getAccuracy() : JSONObject.NULL);
                fix.put("speedMps", best.hasSpeed() ? best.getSpeed() : JSONObject.NULL);
            }
            loc.put("lastFix", fix);
            loc.put("webviewGeolocation", "wired through onGeolocationPermissionsShowPrompt; Android permission is still required");
            out.put("location", loc);

            JSONObject bt = new JSONObject();
            boolean connect = true;
            boolean scan = true;
            if (Build.VERSION.SDK_INT >= 31) {
                connect = activity.hasPermission(Manifest.permission.BLUETOOTH_CONNECT);
                scan = activity.hasPermission(Manifest.permission.BLUETOOTH_SCAN);
            }
            bt.put("connectPermission", connect);
            bt.put("scanPermission", scan);
            BluetoothAdapter adapter = null;
            try {
                adapter = BluetoothAdapter.getDefaultAdapter();
            } catch (Exception ignored) {}
            bt.put("adapter", adapter != null);
            boolean enabled = false;
            JSONArray bonded = new JSONArray();
            String bondedError = "";
            if (adapter != null) {
                try {
                    enabled = adapter.isEnabled();
                } catch (SecurityException e) {
                    bondedError = "isEnabled: " + e.getMessage();
                } catch (Exception e) {
                    bondedError = "isEnabled: " + e.getMessage();
                }
                try {
                    Set<BluetoothDevice> devices = adapter.getBondedDevices();
                    int count = 0;
                    for (BluetoothDevice d : devices) {
                        if (count++ >= 12) break;
                        JSONObject one = new JSONObject();
                        one.put("name", d.getName() == null ? "" : d.getName());
                        one.put("address", d.getAddress() == null ? "" : d.getAddress());
                        one.put("type", d.getType());
                        bonded.put(one);
                    }
                    bt.put("bondedCount", devices.size());
                } catch (SecurityException e) {
                    bondedError = "bondedDevices: " + e.getMessage();
                } catch (Exception e) {
                    bondedError = "bondedDevices: " + e.getMessage();
                }
            }
            bt.put("enabled", enabled);
            bt.put("bonded", bonded);
            bt.put("note", bondedError);
            bt.put("webBluetooth", false);
            bt.put("webBluetoothNote", "Android WebView does not expose navigator.bluetooth; vehicle Bluetooth must enter through this native boundary");
            out.put("bluetooth", bt);
            out.put("scope", "probe only — no continuous GPS tracking, no Bluetooth event listener");
            return out.toString();
        } catch (org.json.JSONException e) {
            return "{\"kind\":\"android-sensor-probe\",\"error\":\"json failed\"}";
        }
    }

    void askPermissions() {
        activity.requestSensorPermissions();
    }
}
