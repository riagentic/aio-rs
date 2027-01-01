package aio.rt;

import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.hardware.biometrics.BiometricManager;
import android.hardware.biometrics.BiometricPrompt;
import android.hardware.usb.UsbDevice;
import android.hardware.usb.UsbDeviceConnection;
import android.hardware.usb.UsbInterface;
import android.hardware.usb.UsbManager;
import android.net.Uri;
import android.os.Bundle;
import android.os.CancellationSignal;
import android.os.Parcel;
import android.os.ParcelFileDescriptor;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyPermanentlyInvalidatedException;
import android.security.keystore.KeyProperties;
import java.security.KeyStore;
import java.util.ArrayList;
import java.util.Base64;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;
import org.json.JSONArray;
import org.json.JSONObject;

/** The app's Rust library: its view runs there, frames cross as base64 text. */
public final class Host {
    static {
        System.loadLibrary("app");
    }

    private Host() {}

    /** Boot the app (once per process); returns the page to load. */
    public static native String start(String filesDir);

    /** A page is loaded and its port posted: it gets a fresh view. */
    public static native void connect();

    /** The page before this one is gone: its view ends, and says no more. */
    public static native void end();

    /** {@link #end}, where the app's aio-rs has it (0.8.5): an older one ends
     *  that view in {@link #connect}. */
    static void endView() {
        try {
            end();
        } catch (UnsatisfiedLinkError e) {
            android.util.Log.i("aio", "the last view ends as the next one connects (aio-rs before 0.8.5)");
        }
    }

    /** A frame from the page. */
    public static native void fromPage(String frame);

    /** Back was pressed: the app's handlers are asked; if none takes it, {@link #notTaken} runs. */
    public static native void back();

    /** The app was opened with this link (one of its schemes). Data, never code. */
    public static native void link(String url);

    /** May the page hold this permission (the app's window says: "media" is the camera)? */
    public static native boolean allows(String permission);

    /** The system picker answered question {@code id}: each document's name and
     *  detached descriptor (null: cancelled), or {@code error}. */
    public static native void answer(long id, String[] names, int[] fds, String error);

    /** An activity started for its result answered (its result code and its
     *  intent as JSON, null: none), an activity that never started (FAILED and
     *  why), or permissions were decided (1: all granted, else 0). */
    public static native void result(long id, int code, String json);

    /** result's code for an activity that never started. */
    static final int FAILED = Integer.MIN_VALUE;

    /** Request codes of its own, away from an activity's (1, 2, 3…). */
    private static final int STARTED = 0xA10, ASKED = 0xA11, NOTICES = 0xA12;
    /** A tapped notification's intent: its route comes as an extra. */
    private static final String NOTICE = "aio.rt.NOTICE", ROUTE = "aio.route";
    /** The activity started for a result and the permissions asked, by the
     *  library's id; -1: none. Only the UI thread touches them. */
    private static long started = -1, asked = -1;
    /** Notifications shown without a tag: each its own. */
    private static int notices;

    /** Start another app's activity for its result (called by the library,
     *  from any thread): the intent as JSON. One at a time: one still up is
     *  answered as cancelled. False: no window. */
    static boolean startFor(long id, String json) {
        MainActivity a = activity;
        if (a == null) return false;
        a.runOnUiThread(() -> {
            if (started >= 0) result(started, android.app.Activity.RESULT_CANCELED, null);
            started = -1;
            try {
                a.startActivityForResult(intent(new JSONObject(json)), STARTED);
                started = id;
            } catch (android.content.ActivityNotFoundException e) {
                result(id, FAILED, "no app on this device takes the intent (" + e.getMessage() + ")");
            } catch (Exception e) {
                result(id, FAILED, "the activity could not be started: " + e);
            }
        });
        return true;
    }

    /** The activity's onActivityResult hands every result here first. True:
     *  it was the library's (startFor), answered. */
    static boolean activityResult(int code, int result, Intent data) {
        if (code != STARTED) return false;
        if (started >= 0) {
            long id = started;
            started = -1;
            result(id, result, resultJson(data));
        }
        return true;
    }

    /** Ask the person for permissions the APK declares (called by the
     *  library, from any thread); one it does not declare is refused by
     *  Android at once. False: no window. */
    static boolean request(long id, String[] permissions) {
        MainActivity a = activity;
        if (a == null) return false;
        a.runOnUiThread(() -> {
            if (asked >= 0) result(asked, 0, null);
            asked = id;
            a.requestPermissions(permissions, ASKED);
        });
        return true;
    }

    /** The activity's onRequestPermissionsResult hands every answer here
     *  first. True: it was the library's (request, or a notice's). */
    static boolean permissionsResult(int code, int[] results) {
        if (code == NOTICES) return true;
        if (code != ASKED) return false;
        if (asked >= 0) {
            long id = asked;
            asked = -1;
            boolean granted = results.length > 0;
            for (int g : results) granted &= g == android.content.pm.PackageManager.PERMISSION_GRANTED;
            result(id, granted ? 1 : 0, null);
        }
        return true;
    }

    /** A notification (called by the library, from any thread): a tap brings
     *  the app forward and goes to {@code route}; one with the same
     *  {@code tag} replaces the last. Android 13 and later shows one only with
     *  POST_NOTIFICATIONS declared ([build.android] permissions) and granted:
     *  the person is asked at the first one, which is not shown. */
    static void notice(String title, String body, String tag, boolean silent, String route) {
        MainActivity a = activity;
        if (a == null) throw new IllegalStateException("no activity yet to notify through");
        a.runOnUiThread(() -> {
            String post = "android.permission.POST_NOTIFICATIONS";
            int granted = android.content.pm.PackageManager.PERMISSION_GRANTED;
            if (android.os.Build.VERSION.SDK_INT >= 33 && a.checkSelfPermission(post) != granted) {
                if (declares(a, post)) a.requestPermissions(new String[] {post}, NOTICES);
                else android.util.Log.w("aio", "a notification was not shown: [build.android] permissions needs " + post);
                return;
            }
            android.app.NotificationManager m = a.getSystemService(android.app.NotificationManager.class);
            String channel = silent ? "aio.quiet" : "aio";
            int importance = silent
                    ? android.app.NotificationManager.IMPORTANCE_LOW
                    : android.app.NotificationManager.IMPORTANCE_DEFAULT;
            CharSequence name = a.getApplicationInfo().loadLabel(a.getPackageManager());
            m.createNotificationChannel(new android.app.NotificationChannel(channel, name, importance));
            Intent i = new Intent(a, a.getClass())
                    .setAction(NOTICE)
                    .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
            if (route != null) i.putExtra(ROUTE, route);
            int id = tag == null ? ++notices : 0;
            // Each notice its own intent (its route): told apart by the request code.
            PendingIntent tap = PendingIntent.getActivity(
                    a, tag == null ? id : tag.hashCode(), i, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            android.app.Notification n = new android.app.Notification.Builder(a, channel)
                    .setSmallIcon(a.getApplicationInfo().icon)
                    .setContentTitle(title)
                    .setContentText(body)
                    .setAutoCancel(true)
                    .setContentIntent(tap)
                    .build();
            m.notify(tag, id, n);
        });
    }

    /** Does the APK declare {@code permission}? */
    private static boolean declares(Context c, String permission) {
        try {
            String[] all = c.getPackageManager()
                    .getPackageInfo(c.getPackageName(), android.content.pm.PackageManager.GET_PERMISSIONS)
                    .requestedPermissions;
            return all != null && java.util.Arrays.asList(all).contains(permission);
        } catch (android.content.pm.PackageManager.NameNotFoundException e) {
            return false;
        }
    }

    /** The activity was opened by an intent (a start, a new one while it
     *  runs): a tapped notification's goes to its route. */
    static void opened(Intent i) {
        if (i != null && NOTICE.equals(i.getAction()) && i.getStringExtra(ROUTE) != null) {
            link("aio-route:" + i.getStringExtra(ROUTE));
        }
    }

    /** A content provider's rows (called by the library): a JSON list of rows,
     *  each column as text (null: null, a blob in base64). */
    static String query(String uri, String[] columns) throws Exception {
        MainActivity a = activity;
        if (a == null) throw new IllegalStateException("no activity yet to read a provider through");
        JSONArray rows = new JSONArray();
        try (android.database.Cursor c = a.getContentResolver().query(Uri.parse(uri), columns, null, null, null)) {
            if (c == null) throw new IllegalStateException("no provider answers " + uri);
            while (c.moveToNext()) {
                JSONArray row = new JSONArray();
                for (int n = 0; n < c.getColumnCount(); n++) {
                    switch (c.getType(n)) {
                        case android.database.Cursor.FIELD_TYPE_NULL:
                            row.put(JSONObject.NULL);
                            break;
                        case android.database.Cursor.FIELD_TYPE_BLOB:
                            row.put(Base64.getEncoder().encodeToString(c.getBlob(n)));
                            break;
                        default:
                            row.put(c.getString(n));
                    }
                }
                rows.put(row);
            }
        }
        return rows.toString();
    }

    /** The intent the library asks for: its action, where it goes, its extras. */
    static Intent intent(JSONObject o) throws Exception {
        Intent i = new Intent(o.getString("action"));
        if (!o.isNull("package")) {
            if (o.isNull("class")) i.setPackage(o.getString("package"));
            else i.setClassName(o.getString("package"), o.getString("class"));
        }
        if (!o.isNull("data")) i.setData(Uri.parse(o.getString("data")));
        i.putExtras(bundle(o.getJSONArray("extras")));
        return i;
    }

    /** Extras from the library's JSON: each {k: name, t: type letter, v: value}. */
    private static Bundle bundle(JSONArray extras) throws Exception {
        Bundle b = new Bundle();
        for (int n = 0; n < extras.length(); n++) {
            JSONObject e = extras.getJSONObject(n);
            String k = e.getString("k");
            switch (e.getString("t")) {
                case "s":
                    b.putString(k, e.getString("v"));
                    break;
                case "i":
                    b.putInt(k, e.getInt("v"));
                    break;
                case "l":
                    b.putLong(k, e.getLong("v"));
                    break;
                case "b":
                    b.putBoolean(k, e.getBoolean("v"));
                    break;
                case "y":
                    b.putByteArray(k, Base64.getDecoder().decode(e.getString("v")));
                    break;
                case "S": {
                    JSONArray v = e.getJSONArray("v");
                    String[] all = new String[v.length()];
                    for (int m = 0; m < all.length; m++) all[m] = v.getString(m);
                    b.putStringArray(k, all);
                    break;
                }
                case "L": {
                    JSONArray v = e.getJSONArray("v");
                    long[] all = new long[v.length()];
                    for (int m = 0; m < all.length; m++) all[m] = v.getLong(m);
                    b.putLongArray(k, all);
                    break;
                }
                case "u":
                    b.putParcelable(k, Uri.parse(e.getString("v")));
                    break;
                case "U": {
                    JSONArray v = e.getJSONArray("v");
                    ArrayList<Uri> all = new ArrayList<>();
                    for (int m = 0; m < v.length(); m++) all.add(Uri.parse(v.getString(m)));
                    b.putParcelableArrayList(k, all);
                    break;
                }
                case "B": {
                    JSONArray v = e.getJSONArray("v");
                    ArrayList<Bundle> all = new ArrayList<>();
                    for (int m = 0; m < v.length(); m++) all.add(bundle(v.getJSONArray(m)));
                    b.putParcelableArrayList(k, all);
                    break;
                }
                default:
                    throw new IllegalArgumentException("the extra " + k + " has an unknown type");
            }
        }
        return b;
    }

    /** A result intent as the library reads it: its data and its extras; with
     *  what this app has no class for (the other app's own Parcelable), the
     *  extras as their parcel's bytes instead. Null: no intent. */
    static String resultJson(Intent data) {
        if (data == null) return null;
        JSONObject o = new JSONObject();
        try {
            if (data.getDataString() != null) o.put("data", data.getDataString());
            Bundle b = data.getExtras();
            if (b == null) return o.toString();
            try {
                o.put("extras", extras(b));
            } catch (RuntimeException e) {
                Parcel p = Parcel.obtain();
                try {
                    p.writeBundle(data.getExtras());
                    o.put("raw", Base64.getEncoder().encodeToString(p.marshall()));
                } finally {
                    p.recycle();
                }
            }
        } catch (org.json.JSONException e) {
            return null;
        }
        return o.toString();
    }

    private static JSONArray extras(Bundle b) throws org.json.JSONException {
        JSONArray out = new JSONArray();
        for (String k : b.keySet()) {
            Object v = b.get(k);
            if (v == null) continue;
            String t;
            Object j;
            if (v instanceof String) {
                t = "s";
                j = v;
            } else if (v instanceof Integer) {
                t = "i";
                j = v;
            } else if (v instanceof Long) {
                t = "l";
                j = v;
            } else if (v instanceof Boolean) {
                t = "b";
                j = v;
            } else if (v instanceof byte[]) {
                t = "y";
                j = Base64.getEncoder().encodeToString((byte[]) v);
            } else if (v instanceof String[]) {
                t = "S";
                j = new JSONArray(java.util.Arrays.asList((String[]) v));
            } else if (v instanceof long[]) {
                t = "L";
                JSONArray a = new JSONArray();
                for (long n : (long[]) v) a.put(n);
                j = a;
            } else if (v instanceof Uri) {
                t = "u";
                j = v.toString();
            } else if (v instanceof Bundle) {
                t = "B";
                j = new JSONArray().put(extras((Bundle) v));
            } else if (v instanceof java.util.List && all((java.util.List<?>) v, String.class)) {
                t = "S";
                j = new JSONArray((java.util.List<?>) v);
            } else if (v instanceof java.util.List && all((java.util.List<?>) v, Uri.class)) {
                t = "U";
                JSONArray a = new JSONArray();
                for (Object u : (java.util.List<?>) v) a.put(u.toString());
                j = a;
            } else if (v instanceof java.util.List && all((java.util.List<?>) v, Bundle.class)) {
                t = "B";
                JSONArray a = new JSONArray();
                for (Object u : (java.util.List<?>) v) a.put(extras((Bundle) u));
                j = a;
            } else {
                t = "o";
                j = v.getClass().getName() + ": " + v;
            }
            out.put(new JSONObject().put("k", k).put("t", t).put("v", j));
        }
        return out;
    }

    /** Is every item of a list (not an empty one) a {@code kind}? */
    private static boolean all(java.util.List<?> list, Class<?> kind) {
        for (Object o : list) if (!kind.isInstance(o)) return false;
        return !list.isEmpty();
    }

    /** A USB device came or went: aio::hw's watches look again. */
    public static native void usbChanged();

    /** Back's default (the page's history, then leave), set by the activity. */
    static volatile Runnable backDefault;

    /** No handler took Back (called by the library, from any thread). */
    static void notTaken() {
        Runnable r = backDefault;
        if (r != null) r.run();
    }

    /** The activity is finishing: let the app's stores finish. */
    public static native void stop();

    interface Sink {
        void frame(String frame);
    }

    static volatile Sink sink;

    /** A frame for the page, from any thread (called by the library). */
    static void toPage(String frame) {
        Sink s = sink;
        if (s != null) s.frame(frame);
    }

    /** The activity showing now (the system picker opens over it). */
    static volatile MainActivity activity;

    /** Ask the system picker (called by the library, from any thread): what 0
     *  one file, 1 several, 2 where to save {@code name}. False: no window. */
    static boolean ask(long id, int what, String title, String[] extensions, String name) {
        MainActivity a = activity;
        if (a == null) return false;
        a.runOnUiThread(() -> a.ask(id, what, title, extensions, name));
        return true;
    }

    /** The Keystore's key of aio::secrets, made once and never handed out;
     *  {@code biometric}: the one used only after the user's fingerprint or face. */
    private static SecretKey key(boolean biometric) throws Exception {
        String alias = biometric ? "aio.secrets.biometric" : "aio.secrets";
        KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
        ks.load(null);
        if (ks.getKey(alias, null) instanceof SecretKey k) return k;
        KeyGenParameterSpec.Builder spec = new KeyGenParameterSpec.Builder(
                        alias, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256);
        // Each use asked for (a strong biometric); enrolling another invalidates it.
        if (biometric) spec.setUserAuthenticationRequired(true);
        KeyGenerator g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        g.init(spec.build());
        return g.generateKey();
    }

    /** {@code plain} sealed (AES-GCM): its 12-byte IV, then the text and tag
     *  (called by the library on a worker thread; blocks while the user is asked). */
    static byte[] seal(boolean biometric, byte[] plain) throws Exception {
        if (biometric) canAsk();
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        try {
            c.init(Cipher.ENCRYPT_MODE, key(biometric));
        } catch (KeyPermanentlyInvalidatedException e) {
            if (!biometric) throw e;
            // A fingerprint enrolled since: what it guarded is lost; a new key guards this.
            KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
            ks.load(null);
            ks.deleteEntry("aio.secrets.biometric");
            c.init(Cipher.ENCRYPT_MODE, key(true));
        }
        byte[] text = biometric ? asked(c, plain) : c.doFinal(plain);
        byte[] iv = c.getIV();
        byte[] out = new byte[iv.length + text.length];
        System.arraycopy(iv, 0, out, 0, iv.length);
        System.arraycopy(text, 0, out, iv.length, text.length);
        return out;
    }

    /** What {@link #seal} made, opened (as it is called). */
    static byte[] open(boolean biometric, byte[] sealed) throws Exception {
        if (sealed.length < 12 + 16) throw new javax.crypto.AEADBadTagException("cut short");
        if (biometric) canAsk();
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.DECRYPT_MODE, key(biometric), new GCMParameterSpec(128, sealed, 0, 12));
        byte[] text = java.util.Arrays.copyOfRange(sealed, 12, sealed.length);
        return biometric ? asked(c, text) : c.doFinal(text);
    }

    /** A fingerprint or face can be asked for here: else why not. */
    @SuppressWarnings("deprecation")
    private static void canAsk() {
        MainActivity a = activity;
        if (a == null) throw new IllegalStateException("no window to ask the user in");
        if (a.checkSelfPermission(android.Manifest.permission.USE_BIOMETRIC)
                != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            throw new UnsupportedOperationException("this app doesn't ask for a fingerprint or face:"
                    + " [build.android] biometric = true in its aio.toml");
        }
        BiometricManager m = a.getSystemService(BiometricManager.class);
        int can = android.os.Build.VERSION.SDK_INT >= 30
                ? m.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG)
                : m.canAuthenticate();
        if (can != BiometricManager.BIOMETRIC_SUCCESS) {
            throw new UnsupportedOperationException(can == BiometricManager.BIOMETRIC_ERROR_NONE_ENROLLED
                    ? "no fingerprint or face is enrolled on this phone"
                    : "this phone has no strong fingerprint or face reader (" + can + ")");
        }
    }

    /** {@code c} run on {@code in} once the user's fingerprint or face unlocks
     *  its key (the system's prompt, over the activity). */
    private static byte[] asked(Cipher c, byte[] in) throws Exception {
        MainActivity a = activity;
        if (a == null) throw new IllegalStateException("no window to ask the user in");
        CompletableFuture<byte[]> done = new CompletableFuture<>();
        a.runOnUiThread(() -> {
            try {
                CharSequence app = a.getApplicationInfo().loadLabel(a.getPackageManager());
                BiometricPrompt p = new BiometricPrompt.Builder(a)
                        .setTitle(app)
                        .setNegativeButton(a.getString(android.R.string.cancel), a.getMainExecutor(),
                                (d, w) -> done.completeExceptionally(new CancellationException("the user cancelled")))
                        .build();
                p.authenticate(new BiometricPrompt.CryptoObject(c), new CancellationSignal(), a.getMainExecutor(),
                        new BiometricPrompt.AuthenticationCallback() {
                            @Override
                            public void onAuthenticationSucceeded(BiometricPrompt.AuthenticationResult r) {
                                try {
                                    done.complete(c.doFinal(in));
                                } catch (Exception e) {
                                    done.completeExceptionally(e);
                                }
                            }

                            @Override
                            public void onAuthenticationError(int code, CharSequence why) {
                                boolean cancelled = code == BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED
                                        || code == BiometricPrompt.BIOMETRIC_ERROR_CANCELED
                                        || code == BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT
                                        || code == BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT_PERMANENT;
                                done.completeExceptionally(cancelled
                                        ? new CancellationException(why.toString())
                                        : new SecurityException(why.toString()));
                            }
                        });
            } catch (Exception e) {
                done.completeExceptionally(e);
            }
        });
        try {
            return done.get();
        } catch (ExecutionException e) {
            throw e.getCause() instanceof Exception x ? x : e;
        }
    }

    /** The app's context for aio::hw, kept from its first call on: devices
     *  plugged in and out are heard from then (usbChanged). */
    private static Context usb;

    private static synchronized Context usb() {
        if (usb != null) return usb;
        MainActivity a = activity;
        if (a == null) throw new IllegalStateException("no activity yet to reach USB through");
        Context c = a.getApplicationContext();
        IntentFilter f = new IntentFilter(UsbManager.ACTION_USB_DEVICE_ATTACHED);
        f.addAction(UsbManager.ACTION_USB_DEVICE_DETACHED);
        // The system's own broadcasts (protected: no app can send them).
        c.registerReceiver(new BroadcastReceiver() {
            @Override
            public void onReceive(Context ctx, Intent i) {
                usbChanged();
            }
        }, f, Context.RECEIVER_EXPORTED);
        usb = c;
        return c;
    }

    /** The USB devices plugged in (called by the library, from any thread), as
     *  JSON: id, vendor, product, class, strings (the serial only once the
     *  app may use the device), each interface's number, class, subclass, protocol. */
    static String usbList() throws Exception {
        UsbManager m = usb().getSystemService(UsbManager.class);
        JSONArray all = new JSONArray();
        for (UsbDevice d : m.getDeviceList().values()) {
            String serial;
            try {
                serial = d.getSerialNumber();
            } catch (SecurityException e) {
                serial = null;
            }
            JSONArray faces = new JSONArray();
            for (int i = 0; i < d.getInterfaceCount(); i++) {
                UsbInterface f = d.getInterface(i);
                if (f.getAlternateSetting() != 0) continue;
                faces.put(new JSONArray().put(f.getId()).put(f.getInterfaceClass())
                        .put(f.getInterfaceSubclass()).put(f.getInterfaceProtocol()));
            }
            all.put(new JSONObject().put("id", d.getDeviceId()).put("vendor", d.getVendorId())
                    .put("product", d.getProductId()).put("class", d.getDeviceClass())
                    .put("manufacturer", orNull(d.getManufacturerName())).put("name", orNull(d.getProductName()))
                    .put("serial", orNull(serial)).put("interfaces", faces));
        }
        return all.toString();
    }

    private static Object orNull(String s) {
        return s == null ? JSONObject.NULL : s;
    }

    /** USB device {@code id} opened (called by the library on a worker thread:
     *  it blocks while the system asks the user, the first time): its
     *  usbfs descriptor, detached for the library. */
    static int usbOpen(int id) throws Exception {
        Context c = usb();
        UsbManager m = c.getSystemService(UsbManager.class);
        UsbDevice d = null;
        for (UsbDevice x : m.getDeviceList().values()) if (x.getDeviceId() == id) d = x;
        if (d == null) throw new java.io.FileNotFoundException("the USB device was unplugged");
        if (!m.hasPermission(d)) askUsb(c, m, d);
        UsbDeviceConnection conn = m.openDevice(d);
        if (conn == null) throw new java.io.IOException("Android did not open the USB device " + d.getDeviceName());
        try {
            return ParcelFileDescriptor.fromFd(conn.getFileDescriptor()).detachFd();
        } finally {
            conn.close();
        }
    }

    /** The system asks the user whether the app may use {@code d}: their answer, waited for. */
    private static void askUsb(Context c, UsbManager m, UsbDevice d) throws Exception {
        // One action per device: two questions at once get their own answers.
        String action = c.getPackageName() + ".AIO_USB." + d.getDeviceId();
        CompletableFuture<Boolean> answered = new CompletableFuture<>();
        BroadcastReceiver r = new BroadcastReceiver() {
            @Override
            public void onReceive(Context ctx, Intent i) {
                answered.complete(i.getBooleanExtra(UsbManager.EXTRA_PERMISSION_GRANTED, false));
            }
        };
        c.registerReceiver(r, new IntentFilter(action), Context.RECEIVER_NOT_EXPORTED);
        try {
            // Mutable: the system adds the answer; explicit: only this app gets it.
            Intent i = new Intent(action).setPackage(c.getPackageName());
            m.requestPermission(d, PendingIntent.getBroadcast(c, d.getDeviceId(), i,
                    PendingIntent.FLAG_MUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));
            if (!answered.get()) {
                String name = d.getProductName() != null ? d.getProductName() : d.getDeviceName();
                throw new SecurityException("the user did not let the app use the USB device " + name);
            }
        } finally {
            c.unregisterReceiver(r);
        }
    }
}
