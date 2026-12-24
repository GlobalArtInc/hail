package dev.globalart.hail;

import static java.nio.charset.StandardCharsets.UTF_8;

import android.app.*;
import android.content.*;
import android.graphics.*;
import android.graphics.drawable.*;
import android.media.AudioAttributes;
import android.media.AudioManager;
import android.media.Ringtone;
import android.media.RingtoneManager;
import android.media.ToneGenerator;
import android.os.*;
import android.text.*;
import android.view.*;
import android.widget.*;
import java.io.*;
import java.security.*;
import java.util.*;
import java.util.concurrent.*;
import java.util.function.Consumer;
import javax.net.ssl.*;
import org.json.*;

public class Main extends Activity {
  static {
    System.loadLibrary("hail_ffi");
  }

  static native byte[] exchange(byte[] bytes);

  static final ScheduledExecutorService worker = Executors.newSingleThreadScheduledExecutor();
  static final int ink = 0xff191935,
      muted = 0xff606181,
      purple = 0xff4844c9,
      light = 0xffececf9,
      bg = 0xfffaf9ff,
      white = -1,
      red = 0xffcf2746;
  ScheduledFuture<?> poll;
  LinearLayout root, body;
  SharedPreferences prefs;
  AudioManager audio;
  Vibrator vibrator;
  Ringtone ringtone;
  ToneGenerator tone;
  int alerting;
  final Set<String> silenced = new HashSet<>();
  JSONObject state = new JSONObject(), contacts, call;
  JSONArray history = new JSONArray();
  boolean skipped, missed, speaker, adding, tight;
  String digits = "", selected = "", query = "", focusId = "";
  int tab;
  Runnable grant;
  TextView timer;
  final String[] tabs = {"Набор", "Избранное", "Недавние", "Контакты"};

  static JSONObject obj(Object... args) {
    JSONObject o = new JSONObject();
    try {
      for (int i = 0; i < args.length; i += 2) o.put((String) args[i], args[i + 1]);
    } catch (JSONException e) {
      throw new IllegalArgumentException(e);
    }
    return o;
  }

  static String bridge(String s) {
    return new String(exchange(s.getBytes(UTF_8)), UTF_8);
  }

  void toast(String s) {
    Toast.makeText(this, s, Toast.LENGTH_LONG).show();
  }

  void send(String cmd, JSONObject args, Consumer<String> done) {
    worker.execute(
        () -> {
          String r = bridge(obj("cmd", cmd, "args", args).toString());
          runOnUiThread(
              () -> {
                if (isDestroyed()) return;
                if (r.startsWith("!")) toast("Ошибка Hail • " + r.substring(1));
                else if (done != null) done.accept(r);
              });
        });
  }

  void command(String cmd, JSONObject args) {
    send(cmd, args, null);
  }

  void start() {
    try {
      File dir = getNoBackupFilesDir();
      new File(dir, "dns.txt").delete();
      TrustManagerFactory factory =
          TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm());
      factory.init((KeyStore) null);
      try (FileOutputStream out = new FileOutputStream(new File(dir, "roots.pem"))) {
        for (TrustManager manager : factory.getTrustManagers())
          if (manager instanceof X509TrustManager)
            for (java.security.cert.X509Certificate cert :
                ((X509TrustManager) manager).getAcceptedIssuers())
              out.write(
                  ("-----BEGIN CERTIFICATE-----\n"
                          + java.util.Base64.getMimeEncoder(64, new byte[] {10})
                              .encodeToString(cert.getEncoded())
                          + "\n"
                          + "-----END CERTIFICATE-----\n")
                      .getBytes(UTF_8));
      }
      String r = bridge("start " + dir);
      if (r.startsWith("!")) throw new IOException(r);
    } catch (Exception e) {
      runOnUiThread(() -> toast("Ошибка запуска Hail " + e.getMessage()));
    }
  }

  void tick() {
    String data = bridge("poll");
    runOnUiThread(
        () -> {
          if (isDestroyed()) return;
          if (data.startsWith("{"))
            try {
              JSONObject next = new JSONObject(data);
              boolean changed = false;
              for (String k :
                  new String[] {
                    "accounts", "calls", "history", "doNotDisturb", "core", "session", "closed"
                  }) changed |= !state.optString(k).equals(next.optString(k));
              state = next;
              if (state.has("session")
                  && !skipped
                  && "none".equals(state.optJSONObject("session").optString("kind"))) {
                skipped = true;
                command("signin_skip", null);
              }
              if (changed) {
                if (state.optBoolean("closed")
                    || state.has("core")
                        && "failed".equals(state.optJSONObject("core").optString("status")))
                  toast("Ошибка запуска SIP. Перезапустите Hail.");
                if (tab == 2) loadHistory();
                draw();
              }
            } catch (JSONException e) {
              toast("Ошибка состояния");
            }
          alert();
          if (timer != null && call != null && call.optLong("answeredAtMs") > 0) {
            long seconds =
                Math.max(0, (System.currentTimeMillis() - call.optLong("answeredAtMs")) / 1000);
            timer.setText(String.format(Locale.ROOT, "%02d:%02d", seconds / 60, seconds % 60));
          }
        });
  }

  public void onCreate(Bundle b) {
    super.onCreate(b);
    audio = getSystemService(AudioManager.class);
    vibrator = getSystemService(Vibrator.class);
    prefs = getSharedPreferences("local", 0);
    selected = prefs.getString("line", "");
    try {
      contacts = new JSONObject(prefs.getString("contacts", "{}"));
    } catch (Exception e) {
      contacts = obj();
    }
    root = layout(false);
    root.setOnApplyWindowInsetsListener(
        (v, i) -> {
          v.setPadding(
              i.getSystemWindowInsetLeft(),
              i.getSystemWindowInsetTop(),
              i.getSystemWindowInsetRight(),
              i.getSystemWindowInsetBottom());
          return i;
        });
    root.addOnLayoutChangeListener(
        (v, left, top, right, bottom, oldL, oldT, oldR, oldB) -> {
          if (call != null && bottom - top != oldB - oldT) v.post(this::draw);
        });
    setContentView(root);
    draw();
    worker.execute(this::start);
    poll = worker.scheduleWithFixedDelay(this::tick, 150, 300, TimeUnit.MILLISECONDS);
  }

  public void onDestroy() {
    poll.cancel(false);
    alerting = AudioManager.RINGER_MODE_SILENT;
    quiet();
    super.onDestroy();
  }

  int ring() {
    JSONArray calls = array("calls");
    int ring = 0;
    boolean busy = false;
    for (int i = 0; i < calls.length(); i++) {
      JSONObject c = calls.optJSONObject(i);
      if (!c.optString("phase").equals("incoming")) busy = true;
      else if (!silenced.contains(c.optString("id"))) ring = 1;
    }
    return busy ? ring * 2 : ring;
  }

  void quiet() {
    if (ringtone != null) ringtone.stop();
    ringtone = null;
    vibrator.cancel();
    if (tone != null) {
      tone.stopTone();
      tone.release();
    }
    tone = null;
  }

  void alert() {
    JSONArray calls = array("calls");
    Set<String> ids = new HashSet<>();
    for (int i = 0; i < calls.length(); i++) ids.add(calls.optJSONObject(i).optString("id"));
    silenced.retainAll(ids);
    int ring = ring(),
        mode = ring == 0 ? AudioManager.RINGER_MODE_SILENT : ring == 2 ? -1 : audio.getRingerMode();
    if (mode == alerting) return;
    alerting = mode;
    quiet();
    AudioAttributes attributes =
        new AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build();
    if (mode == -1)
      try {
        tone = new ToneGenerator(AudioManager.STREAM_VOICE_CALL, 80);
        if (!tone.startTone(ToneGenerator.TONE_SUP_CALL_WAITING))
          toast("Не удалось включить сигнал второго вызова");
      } catch (RuntimeException e) {
        toast("Не удалось включить сигнал второго вызова");
      }
    if (mode == AudioManager.RINGER_MODE_NORMAL) {
      ringtone =
          RingtoneManager.getRingtone(
              this, RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE));
      if (ringtone != null) {
        ringtone.setLooping(true);
        ringtone.play();
      }
    }
    if (mode == AudioManager.RINGER_MODE_NORMAL || mode == AudioManager.RINGER_MODE_VIBRATE)
      vibrator.vibrate(VibrationEffect.createWaveform(new long[] {0, 1000, 1000}, 0), attributes);
  }

  int dp(int n) {
    return Math.round(n * getResources().getDisplayMetrics().density);
  }

  LinearLayout layout(boolean row) {
    LinearLayout l = new LinearLayout(this);
    l.setOrientation(row ? 0 : 1);
    l.setGravity(Gravity.CENTER_VERTICAL);
    return l;
  }

  void add(LinearLayout parent, View v, int w, int h, float weight, int margin) {
    LinearLayout.LayoutParams p =
        new LinearLayout.LayoutParams(w < 0 ? w : dp(w), h < 0 ? h : dp(h), weight);
    p.setMargins(dp(margin), dp(margin), dp(margin), dp(margin));
    parent.addView(v, p);
  }

  void line(LinearLayout p, View v, int h) {
    add(p, v, -1, h, 0, 3);
  }

  void slot(LinearLayout p, View v) {
    add(p, v, 0, -1, 1, 4);
  }

  void box(View v, int color, int radius) {
    GradientDrawable g = new GradientDrawable();
    g.setColor(color);
    g.setCornerRadius(dp(radius));
    v.setBackground(g);
  }

  TextView text(String s, int size, int color) {
    TextView t = new TextView(this);
    t.setText(s);
    t.setTextSize(size);
    t.setTextColor(color);
    t.setGravity(Gravity.CENTER);
    t.setMaxLines(2);
    t.setEllipsize(TextUtils.TruncateAt.END);
    return t;
  }

  TextView button(String s, int color, int fill, Runnable action) {
    TextView t = text(s, 16, color);
    t.setTypeface(Typeface.DEFAULT_BOLD);
    box(t, fill, 48);
    t.setOnClickListener(v -> action.run());
    return t;
  }

  ImageView symbol(String key, int tint) {
    ImageView image = new ImageView(this);
    image.setImageResource(getResources().getIdentifier(key, "drawable", getPackageName()));
    image.setColorFilter(tint);
    image.setScaleType(ImageView.ScaleType.CENTER_INSIDE);
    return image;
  }

  void heading(String title) {
    TextView t = text(title, 31, ink);
    t.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
    line(body, t, 62);
  }

  JSONArray array(String key) {
    JSONArray a = state.optJSONArray(key);
    return a == null ? new JSONArray() : a;
  }

  JSONObject account() {
    JSONArray a = array("accounts");
    for (int i = 0; i < a.length(); i++)
      if (a.optJSONObject(i).optString("id").equals(selected)) return a.optJSONObject(i);
    return a.optJSONObject(0);
  }

  void navigate(int i) {
    tab = i;
    query = "";
    if (i == 2) loadHistory();
    draw();
  }

  void draw() {
    root.removeAllViews();
    timer = null;
    JSONArray calls = array("calls");
    JSONObject old = call;
    call = calls.optJSONObject(calls.length() - 1);
    for (int i = 0; i < calls.length(); i++) {
      JSONObject c = calls.optJSONObject(i);
      if (c.optString("id").equals(focusId)) call = c;
      if (c.optString("phase").equals("incoming")) {
        call = c;
        adding = false;
        break;
      }
    }
    if (call == null && old != null) {
      audio.setSpeakerphoneOn(false);
      audio.setMode(AudioManager.MODE_NORMAL);
      speaker = false;
      adding = false;
      getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    }
    if (call != null && !adding) {
      active();
      return;
    }
    root.setBackgroundColor(bg);
    root.setSystemUiVisibility(
        View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR);
    LinearLayout bar = layout(true);
    bar.setPadding(dp(15), 0, dp(15), 0);
    line(root, bar, 56);
    JSONObject a = account();
    String label =
        a == null
            ? "＋  Аккаунт"
            : ("registered".equals(a.optString("status")) ? "🟢  " : "○  ")
                + a.optString("label")
                + "  ﹀";
    add(bar, button(label, ink, light, this::choose), 177, 46, 0, 1);
    slot(bar, new View(this));
    ImageView settings = symbol("settings", muted);
    box(settings, light, 25);
    settings.setOnClickListener(v -> navigate(4));
    settings.setContentDescription("Настройки");
    add(bar, settings, 46, 46, 0, 1);
    if (adding)
      line(
          root,
          button(
              "Вернуться к вызову",
              white,
              purple,
              () -> {
                adding = false;
                draw();
              }),
          44);
    body = layout(false);
    body.setPadding(dp(14), 0, dp(14), 0);
    if (tab == 0) {
      add(root, body, -1, 0, 1, 0);
      pad();
    } else {
      ScrollView scroll = new ScrollView(this);
      scroll.addView(body);
      add(root, scroll, -1, 0, 1, 0);
      if (tab == 4) accounts();
      else if (tab == 2) recent();
      else people();
    }
    LinearLayout nav = layout(true);
    nav.setBackgroundColor(light);
    add(root, nav, -1, 86, 0, 0);
    for (int i = 0; i < 4; i++) {
      final int n = i;
      LinearLayout item = layout(false);
      item.setGravity(Gravity.CENTER);
      slot(nav, item);
      ImageView icon =
          symbol(new String[] {"pad", "star", "recent", "users"}[i], i == tab ? purple : muted);
      if (i == tab) box(icon, 0xffdcdafe, 24);
      add(item, icon, 64, 34, 0, 0);
      line(item, text(tabs[i], 12, i == tab ? ink : muted), 21);
      item.setOnClickListener(v -> navigate(n));
    }
  }

  void pad() {
    TextView number =
        text(
            digits.isEmpty() ? "Введите номер" : digits,
            digits.isEmpty() ? 22 : digits.length() > 11 ? 24 : 36,
            digits.isEmpty() ? muted : ink);
    number.setSingleLine();
    number.setEllipsize(TextUtils.TruncateAt.START);
    add(body, number, -1, 0, 1.6f, 1);
    number.setOnClickListener(
        v ->
            prompt(
                "Номер или SIP-адрес",
                digits,
                s -> {
                  digits = s;
                  draw();
                }));
    String match = "";
    for (Iterator<String> it = contacts.keys(); it.hasNext(); ) {
      String id = it.next();
      if (!digits.isEmpty() && id.startsWith(digits)) {
        match = id;
        break;
      }
    }
    String target = match;
    TextView chip =
        button(
            name(target),
            purple,
            target.isEmpty() ? bg : light,
            () -> {
              if (!target.isEmpty()) card(target);
            });
    add(body, chip, -1, 0, .75f, 8);
    for (int i = 0; i < 4; i++) {
      LinearLayout row = layout(true);
      add(body, row, -1, 0, 1.45f, 0);
      for (int j = 0; j < 3; j++) {
        int index = i * 3 + j;
        String d = "123456789*0#".substring(index, index + 1);
        LinearLayout key = layout(false);
        box(key, 0xffe9e9f6, 52);
        slot(row, key);
        key.setGravity(Gravity.CENTER);
        add(key, text(d, 32, ink), -1, 0, 2, 0);
        String sub =
            new String[] {"", "ABC", "DEF", "GHI", "JKL", "MNO", "PQRS", "TUV", "WXYZ", "", "+", ""}
                [index];
        TextView letters = text(sub, 11, muted);
        letters.setLetterSpacing(.12f);
        add(key, letters, -1, 0, 1, 0);
        key.setOnClickListener(
            v -> {
              if (digits.length() < 64) digits += d;
              draw();
            });
        if (index == 10)
          key.setOnLongClickListener(
              v -> {
                digits = "+" + digits;
                draw();
                return true;
              });
      }
    }
    LinearLayout row = layout(true);
    add(body, row, -1, 0, 1.55f, 3);
    TextView plus = button("＋", ink, bg, () -> editPerson("", digits));
    plus.setTextSize(25);
    slot(row, plus);
    LinearLayout action = layout(true);
    action.setGravity(Gravity.CENTER);
    box(action, purple, 52);
    add(action, symbol("phone", white), 24, 24, 0, 3);
    TextView title = text("Вызов", 17, white);
    title.setTypeface(Typeface.DEFAULT_BOLD);
    add(action, title, -2, -2, 0, 3);
    action.setOnClickListener(v -> dial(digits));
    add(row, action, 0, -1, 2.6f, 9);
    TextView erase =
        button(
            "C",
            ink,
            bg,
            () -> {
              if (!digits.isEmpty())
                digits = digits.substring(0, digits.offsetByCodePoints(digits.length(), -1));
              draw();
            });
    erase.setTextSize(22);
    erase.setOnLongClickListener(
        v -> {
          digits = "";
          draw();
          return true;
        });
    slot(row, erase);
  }

  EditText field(LinearLayout form, String hint, String value) {
    EditText e = new EditText(this);
    e.setSingleLine();
    e.setHint(hint);
    e.setText(value);
    e.setTextSize(16);
    e.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
    line(form, e, 52);
    return e;
  }

  String val(EditText e) {
    return e.getText().toString().trim();
  }

  void prompt(String title, String initial, Consumer<String> done) {
    EditText input = new EditText(this);
    input.setText(initial);
    input.setSingleLine();
    new AlertDialog.Builder(this)
        .setTitle(title)
        .setView(input)
        .setPositiveButton("Готово", (d, i) -> done.accept(val(input)))
        .setNegativeButton("Отмена", null)
        .show();
  }

  void choose() {
    JSONArray a = array("accounts");
    if (a.length() == 0) {
      edit(null);
      return;
    }
    String[] lines = new String[a.length() + 1];
    for (int i = 0; i < a.length(); i++) lines[i] = a.optJSONObject(i).optString("label");
    lines[a.length()] = "＋ Добавить аккаунт";
    new AlertDialog.Builder(this)
        .setTitle("Линия для звонков")
        .setItems(
            lines,
            (d, i) -> {
              if (i == a.length()) {
                edit(null);
                return;
              }
              selected = a.optJSONObject(i).optString("id");
              prefs.edit().putString("line", selected).apply();
              draw();
            })
        .show();
  }

  void accounts() {
    heading("Аккаунты");
    JSONArray a = array("accounts");
    for (int i = 0; i < a.length(); i++) {
      JSONObject item = a.optJSONObject(i);
      String status = item.optString("status");
      String info =
          "registered".equals(status)
              ? "Подключено"
              : "failed".equals(status)
                  ? "Ошибка регистрации"
                  : "waiting_network".equals(status) ? "Нет сети" : "Подключение…";
      line(
          body,
          button(
              item.optString("label") + "  ·  " + info + "\n" + item.optString("address"),
              ink,
              light,
              () -> edit(item)),
          84);
    }
    line(body, button("＋   Добавить SIP-аккаунт", white, purple, () -> edit(null)), 56);
    boolean dnd = state.optBoolean("doNotDisturb");
    line(
        body,
        button(
            "Не беспокоить    " + (dnd ? "Вкл" : "Выкл"),
            purple,
            light,
            () -> command("call_set_dnd", obj("enabled", !dnd))),
        54);
    String policy = "https://github.com/GlobalArtInc/hail/blob/main/docs/PRIVACY.md";
    Intent open = Intent.createChooser(new Intent(Intent.ACTION_VIEW, android.net.Uri.parse(policy)), null);
    line(body, button("Политика конфиденциальности", purple, light, () -> startActivity(open)), 54);
    line(body, text("Hail   ·   Android   ·   0.1.0", 14, muted), 52);
    line(body, text("После перезапуска введите пароль снова.", 14, muted), 66);
  }

  Spinner select(LinearLayout form, String[] values, String value) {
    Spinner s = new Spinner(this);
    s.setAdapter(
        new ArrayAdapter<String>(this, android.R.layout.simple_spinner_dropdown_item, values));
    s.setSelection(Math.max(0, Arrays.asList(values).indexOf(value)));
    line(form, s, 46);
    return s;
  }

  void edit(JSONObject a) {
    JSONObject m = a == null ? obj() : a.optJSONObject("manual");
    if (m == null) return;
    LinearLayout form = layout(false);
    form.setPadding(dp(20), 0, dp(20), 0);
    ScrollView sc = new ScrollView(this);
    sc.addView(form);
    EditText label = field(form, "Название линии", a == null ? "" : a.optString("label"));
    EditText user = field(form, "SIP-номер", m.optString("username"));
    EditText domain = field(form, "Сервер", m.optString("domain"));
    EditText password = field(form, "Пароль", "");
    password.setInputType(129);
    EditText auth =
        field(form, "Логин авторизации", m.isNull("authUser") ? "" : m.optString("authUser"));
    EditText port = field(form, "Порт", m.isNull("port") ? "" : m.optString("port"));
    port.setInputType(2);
    line(form, text("Транспорт", 14, muted), 22);
    Spinner transport =
        select(form, new String[] {"tls", "tcp", "udp", "auto"}, m.optString("transport"));
    line(form, text("Шифрование SRTP", 14, muted), 22);
    Spinner srtp = select(form, new String[] {"required", "optional", "off"}, m.optString("srtp"));
    AlertDialog.Builder builder =
        new AlertDialog.Builder(this)
            .setTitle("SIP-аккаунт")
            .setView(sc)
            .setNegativeButton("Отмена", null)
            .setPositiveButton("Сохранить", null);
    if (a != null)
      builder.setNeutralButton(
          "Удалить",
          (d, i) ->
              new AlertDialog.Builder(this)
                  .setMessage("Удалить аккаунт?")
                  .setPositiveButton(
                      "Удалить", (x, y) -> command("manual_delete", obj("id", a.optString("id"))))
                  .setNegativeButton("Отмена", null)
                  .show());
    AlertDialog dialog = builder.show();
    dialog
        .getButton(-1)
        .setOnClickListener(
            v -> {
              if (val(user).isEmpty() || val(domain).isEmpty()) {
                toast("Введите номер и сервер");
                return;
              }
              if (!transport.getSelectedItem().equals("tls")
                  && !transport.getSelectedItem().equals("auto")
                  && !srtp.getSelectedItem().equals("off")) {
                toast("Для SRTP выберите TLS");
                return;
              }
              JSONObject input =
                  obj(
                      "username",
                      val(user),
                      "domain",
                      val(domain),
                      "label",
                      val(label).isEmpty() ? val(user) : val(label),
                      "password",
                      password.length() == 0 ? null : password.getText().toString(),
                      "authUser",
                      val(auth).isEmpty() ? null : val(auth),
                      "transport",
                      transport.getSelectedItem(),
                      "srtp",
                      srtp.getSelectedItem());
              try {
                if (port.length() > 0) input.put("port", Integer.parseInt(val(port)));
              } catch (Exception e) {
                toast("Проверьте порт");
                return;
              }
              send(
                  a == null ? "manual_create" : "manual_update",
                  a == null ? input : obj("id", a.optString("id"), "input", input),
                  r -> {
                    dialog.dismiss();
                    navigate(4);
                  });
            });
  }

  String name(String id) {
    JSONObject person = contacts.optJSONObject(id);
    return person == null ? id : person.optString("name");
  }

  String label(JSONObject record) {
    String peer = record.optString("peer"),
        user = peer.replaceFirst("^sips?:", "").split("@", 2)[0],
        shown = record.isNull("displayName") ? "" : record.optString("displayName");
    if (contacts.optJSONObject(peer) != null) return name(peer);
    if (contacts.optJSONObject(user) != null) return name(user);
    return shown.isEmpty() ? peer : shown;
  }

  int u(int n) {
    return tight ? n * 3 / 4 : n;
  }

  void save() {
    prefs.edit().putString("contacts", contacts.toString()).apply();
    draw();
  }

  void editPerson(String old, String number) {
    LinearLayout form = layout(false);
    EditText title = field(form, "Имя", name(old)),
        phone = field(form, "Номер или SIP-адрес", number);
    new AlertDialog.Builder(this)
        .setTitle("Контакт")
        .setView(form)
        .setPositiveButton(
            "Сохранить",
            (d, i) -> {
              if (val(title).isEmpty() || val(phone).isEmpty()) {
                toast("Заполните имя и номер");
                return;
              }
              JSONObject prev = contacts.optJSONObject(old);
              try {
                contacts.remove(old);
                contacts.put(
                    val(phone),
                    obj("name", val(title), "star", prev != null && prev.optBoolean("star")));
                save();
              } catch (JSONException e) {
                toast("Не удалось сохранить");
              }
            })
        .setNegativeButton("Отмена", null)
        .show();
  }

  void card(String id) {
    JSONObject p = contacts.optJSONObject(id);
    boolean star = p.optBoolean("star");
    new AlertDialog.Builder(this)
        .setTitle(name(id) + "\n" + id)
        .setItems(
            new String[] {
              "Позвонить", star ? "Убрать из избранного" : "В избранное", "Изменить", "Удалить"
            },
            (d, i) -> {
              if (i == 0) dial(id);
              if (i == 1)
                try {
                  p.put("star", !star);
                  save();
                } catch (JSONException ignored) {
                }
              if (i == 2) editPerson(id, id);
              if (i == 3)
                new AlertDialog.Builder(this)
                    .setMessage("Удалить контакт?")
                    .setPositiveButton(
                        "Удалить",
                        (x, y) -> {
                          contacts.remove(id);
                          save();
                        })
                    .setNegativeButton("Отмена", null)
                    .show();
            })
        .show();
  }

  void people() {
    heading(tabs[tab]);
    line(body, button("＋   Новый контакт", purple, light, () -> editPerson("", "")), 50);
    if (tab == 3)
      line(
          body,
          button(
              query.isEmpty() ? "Поиск по имени или номеру" : query,
              muted,
              light,
              () ->
                  prompt(
                      "Поиск",
                      query,
                      s -> {
                        query = s;
                        draw();
                      })),
          48);
    ArrayList<String> keys = new ArrayList<>();
    contacts.keys().forEachRemaining(keys::add);
    keys.sort(Comparator.comparing(this::name));
    LinearLayout row = null;
    int count = 0;
    for (String id : keys) {
      boolean star = contacts.optJSONObject(id).optBoolean("star");
      if (tab == 1 && !star) continue;
      if (!(name(id) + " " + id).toLowerCase().contains(query.toLowerCase())) continue;
      TextView t = button((star ? "★  " : "") + name(id) + "\n" + id, ink, light, () -> card(id));
      box(t, light, 22);
      if (tab == 1) {
        if (count % 2 == 0) {
          row = layout(true);
          line(body, row, 122);
        }
        slot(row, t);
      } else line(body, t, 72);
      count++;
    }
    if (count == 0)
      line(
          body,
          text(
              tab == 1 ? "Добавьте контакт в избранное из его карточки" : "Контактов нет",
              16,
              muted),
          100);
  }

  void loadHistory() {
    send(
        "history_page",
        obj(),
        r -> {
          try {
            history = new JSONObject(r).getJSONArray("entries");
            if (tab == 2) draw();
          } catch (Exception e) {
            toast("История недоступна");
          }
        });
  }

  void recent() {
    heading(tabs[2]);
    LinearLayout filter = layout(true);
    line(body, filter, 56);
    for (int i = 0; i < 2; i++) {
      boolean m = i == 1;
      slot(
          filter,
          button(
              (m == missed ? "✓  " : "") + (m ? "Пропущенные" : "Все"),
              ink,
              m == missed ? 0xffdedcff : light,
              () -> {
                missed = m;
                draw();
              }));
    }
    int count = 0;
    for (int i = 0; i < history.length(); i++) {
      JSONObject h = history.optJSONObject(i);
      String kind = h.optString("kind");
      boolean lost = "missed".equals(kind);
      if (missed && !lost) continue;
      String id = h.optString("peer"),
          when =
              android.text.format.DateFormat.format("dd.MM  HH:mm", h.optLong("startedAtMs"))
                  .toString();
      TextView t =
          button(
              label(h)
                  + "\n"
                  + (lost
                      ? "Пропущенный"
                      : "outgoing".equals(kind)
                          ? "Исходящий"
                          : "answered".equals(kind) ? "Входящий" : "Отклонённый")
                  + "   "
                  + when,
              lost ? red : ink,
              light,
              () -> {
                digits = id;
                navigate(0);
              });
      box(t, light, 18);
      line(body, t, 76);
      count++;
    }
    if (count == 0) line(body, text("Звонков пока нет", 17, muted), 100);
  }

  void mic(Runnable r) {
    if (checkSelfPermission("android.permission.RECORD_AUDIO") == 0) r.run();
    else {
      grant = r;
      requestPermissions(new String[] {"android.permission.RECORD_AUDIO"}, 1);
    }
  }

  public void onRequestPermissionsResult(int code, String[] names, int[] result) {
    if (grant != null && result.length > 0 && result[0] == 0) grant.run();
    else toast("Для звонка нужен микрофон");
    grant = null;
  }

  void dial(String target) {
    if (target.isEmpty()) {
      toast("Введите номер");
      return;
    }
    JSONObject a = account();
    if (a == null) {
      edit(null);
      return;
    }
    mic(
        () ->
            send(
                "call_dial",
                obj("accountId", a.optString("id"), "target", target),
                r -> {
                  digits = "";
                  focusId = "";
                  adding = false;
                  draw();
                }));
  }

  void active() {
    getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
    root.setSystemUiVisibility(0);
    root.setBackground(
        new GradientDrawable(
            GradientDrawable.Orientation.TOP_BOTTOM, new int[] {0xff454494, 0xff151735}));
    int audioMode = ring() == 1 ? AudioManager.MODE_NORMAL : AudioManager.MODE_IN_COMMUNICATION;
    if (audio.getMode() != audioMode) audio.setMode(audioMode);
    String id = call.optString("id"),
        phase = call.optString("phase"),
        peer = call.optString("peer");
    String number = peer.replaceFirst("^sips?:", "").split("@", 2)[0];
    String display = label(call);
    if (display.equals(peer)) display = number;
    int room =
        Math.round(
            (root.getHeight() - root.getPaddingTop() - root.getPaddingBottom())
                / getResources().getDisplayMetrics().density);
    tight = room > 0 && room < 654 + 48 * (array("calls").length() - 1);
    for (int i = 0; i < array("accounts").length(); i++) {
      JSONObject a = array("accounts").optJSONObject(i);
      if (a.optString("id").equals(call.optString("accountId"))) {
        add(
            root,
            button(
                a.optString("label") + "  ·  SIP",
                white,
                0x22ffffff,
                () -> toast(a.optString("address"))),
            164,
            u(46),
            0,
            u(16));
      }
    }
    JSONObject ref = obj("callId", id);
    for (int i = 0; i < array("calls").length(); i++) {
      JSONObject other = array("calls").optJSONObject(i);
      if (!id.equals(other.optString("id")))
        line(
            root,
            button(
                label(other),
                white,
                0x33ffffff,
                () -> {
                  focusId = other.optString("id");
                  draw();
                }),
            u(42));
    }
    TextView avatar =
        text(display.isEmpty() ? "#" : display.substring(0, 1).toUpperCase(), 44, ink);
    box(avatar, light, 55);
    LinearLayout hero = layout(false);
    hero.setGravity(Gravity.CENTER);
    add(root, hero, -1, 0, 1, 0);
    add(hero, avatar, 108, 108, 0, 12);
    int rest = dp(u(58) + u(32) + u(46) + 18 + 24);
    hero.addOnLayoutChangeListener(
        (v, l, t, r, b, oldL, oldT, oldR, oldB) -> {
          int size = Math.max(dp(64), Math.min(dp(108), b - t - rest));
          LinearLayout.LayoutParams p = (LinearLayout.LayoutParams) avatar.getLayoutParams();
          if (p.height != size) {
            p.width = size;
            p.height = size;
            avatar.setLayoutParams(p);
          }
        });
    line(hero, text(display, 30, white), u(58));
    line(hero, text(peer, 15, 0xffd4d4f9), u(32));
    boolean incoming = phase.equals("incoming"),
        held = call.optString("media").equals("held"),
        mute = call.optBoolean("muted");
    timer =
        text(
            incoming ? "Входящий вызов" : phase.equals("established") ? "00:00" : "Вызов…",
            19,
            white);
    line(hero, timer, u(46));
    if (incoming)
      line(
          root,
          button(
              "Ответить",
              white,
              0xff20875f,
              () ->
                  mic(
                      () -> {
                        silenced.add(id);
                        alert();
                        if (silenced.contains(id))
                          audio.setMode(AudioManager.MODE_IN_COMMUNICATION);
                        command("call_answer", ref);
                      })),
          62);
    else {
      Runnable[] actions = {
        () -> command("call_set_mute", obj("callId", id, "muted", !mute)),
        () ->
            prompt(
                "Тональный набор", "", s -> command("call_dtmf", obj("callId", id, "digits", s))),
        () -> {
          speaker = !speaker;
          audio.setSpeakerphoneOn(speaker);
          draw();
        },
        () -> command(held ? "call_resume" : "call_hold", ref),
        () -> {
          adding = true;
          digits = "";
          navigate(0);
        },
        () ->
            prompt(
                "Перевести на номер",
                "",
                s -> command("call_transfer_blind", obj("callId", id, "target", s)))
      };
      String[] labels = {
        mute ? "Вкл. звук" : "Микрофон",
        "Клавиши",
        "Динамик",
        held ? "Продолжить" : "Удержание",
        "Добавить",
        "Перевести"
      };
      for (int i = 0; i < 2; i++) {
        LinearLayout row = layout(true);
        line(root, row, u(96));
        for (int j = i * 3; j < i * 3 + 3; j++) {
          LinearLayout tile = layout(false);
          tile.setGravity(Gravity.CENTER);
          slot(row, tile);
          ImageView control =
              symbol(new String[] {"mic", "pad", "volume", "pause", "plus", "transfer"}[j], white);
          box(
              control,
              (j == 0 && mute || j == 2 && speaker || j == 3 && held) ? purple : 0x33ffffff,
              24);
          add(tile, control, 94, u(54), 0, 1);
          line(tile, text(labels[j], 13, white), 22);
          Runnable click = actions[j];
          tile.setOnClickListener(v -> click.run());
        }
      }
    }
    LinearLayout end = layout(true);
    end.setGravity(Gravity.CENTER);
    ImageView hang = symbol("phone", white);
    hang.setRotation(135);
    LinearLayout endButton = layout(true);
    box(endButton, 0xffed4e5c, 44);
    endButton.setGravity(Gravity.CENTER);
    add(endButton, hang, 30, 30, 0, 0);
    endButton.setContentDescription(incoming ? "Отклонить" : "Завершить");
    endButton.setOnClickListener(
        v -> {
          if (incoming) {
            silenced.add(id);
            alert();
            command("call_decline", ref);
          } else command("call_hangup", ref);
        });
    add(end, endButton, 152, u(66), 0, 0);
    line(root, end, u(116));
  }

  public void onBackPressed() {
    if (adding) {
      adding = false;
      draw();
    } else if (tab != 0) navigate(0);
    else super.onBackPressed();
  }
}
