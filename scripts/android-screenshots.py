import argparse
import json
import os
import re
import secrets
import shlex
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ET
from pathlib import Path
from xml.sax.saxutils import escape

PACKAGE = "dev.globalart.hail.test"
ACTIVITY = PACKAGE + "/dev.globalart.hail.Main"
DATA_DIR = "/data/data/" + PACKAGE
REMOTE_DUMP = "/data/local/tmp/ui.xml"
SIP_USER = "101"
SIP_HOST = "10.0.2.2"
SIP_PORT = "5060"
LINE_NAME = "Hail"
WIDTH = 1080
HEIGHT = 1920
MAX_FILES = 8
CONFIG_DIR = Path(__file__).resolve().parent / "android-screenshots"
CONFIG_FILES = ("pjsip.conf", "extensions.conf", "logger.conf")
ASTERISK_DIR = "/etc/asterisk"
EDIT_CLASS = "android.widget.EditText"
SCROLL_CLASS = "android.widget.ScrollView"
APP_LOG_DIR = DATA_DIR + "/no_backup/logs"
APP_LOG = APP_LOG_DIR + "/hail.log"
ASTERISK_LOG = "/var/log/asterisk/full"
SIP_MARKER = re.compile(r"<---.*--->")
LOG_PREFIX = re.compile(r"^\[[^\]]+\]\s+[A-Z]+\[\d+\]")
BYE_HEADER = re.compile(r"^(via|v|contact|m|call-id|i)\s*:", re.I)
BYE_CSEQ = re.compile(r"^cseq\s*:\s*\d+\s+BYE\b", re.I)
SIP_SECRET_HEADER = re.compile(r"^(authorization|proxy-authorization|www-authenticate)\s*:", re.I)

CONTACTS = (
    ("600", "Эхо-тест", True),
    ("601", "Анна Соколова", True),
    ("602", "Дмитрий Волков", True),
    ("603", "Мария Орлова", False),
    ("604", "Иван Кузнецов", True),
    ("605", "Елена Морозова", False),
    ("606", "Сергей Лебедев", False),
    ("607", "Ольга Новикова", True),
    ("608", "Павел Громов", False),
)

FIXED_DATE_COMMAND = "date 061511502026.00"

SECRET = ""
DEBUG_DIR = None


class StepError(Exception):
    pass


def say(message):
    text = str(message)
    if SECRET:
        text = text.replace(SECRET, "***")
    print(text, flush=True)


def step(title):
    say("== " + title)


def tail_text(data, limit=1500):
    text = data.decode("utf-8", "replace") if isinstance(data, bytes) else str(data)
    text = text.strip()
    return text[-limit:]


def run(args, timeout=60, check=True):
    label = " ".join(args)[:160]
    try:
        done = subprocess.run(
            args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=timeout
        )
    except subprocess.TimeoutExpired:
        raise StepError("timeout after %ss: %s" % (timeout, label)) from None
    if check and done.returncode != 0:
        raise StepError(
            "exit %d: %s\n%s" % (done.returncode, label, tail_text(done.stdout + done.stderr))
        )
    return done


def decode(done):
    return done.stdout.decode("utf-8", "replace").replace("\r", "")


def shell(command, timeout=60, check=True):
    return decode(run(["adb", "shell", command], timeout, check))


def asterisk(command, timeout=30):
    return decode(run(["sudo", "asterisk", "-rx", command], timeout))


def wait_boot(timeout):
    deadline = time.monotonic() + timeout
    while True:
        try:
            if shell("getprop sys.boot_completed", 15).strip() == "1":
                return
        except StepError:
            pass
        if time.monotonic() > deadline:
            raise StepError("the device did not report sys.boot_completed in %ss" % timeout)
        time.sleep(2)


def setup_asterisk(password):
    work = Path(tempfile.mkdtemp(prefix="asterisk-conf."))
    try:
        for name in CONFIG_FILES:
            target = work / name
            text = (CONFIG_DIR / name).read_text(encoding="utf-8")
            target.write_text(text.replace("__PASSWORD__", password), encoding="utf-8")
            os.chmod(target, 0o600)
            run(
                [
                    "sudo", "install", "-o", "asterisk", "-g", "asterisk", "-m", "0640",
                    str(target), ASTERISK_DIR + "/" + name,
                ]
            )
    finally:
        shutil.rmtree(work, ignore_errors=True)
    run(["sudo", "systemctl", "restart", "asterisk"], 120)
    deadline = time.monotonic() + 90
    while True:
        try:
            asterisk("core waitfullybooted", 30)
            break
        except StepError as error:
            if time.monotonic() > deadline:
                raise StepError("asterisk did not come up: %s" % error) from None
            time.sleep(2)
    transports = asterisk("pjsip show transports")
    if "transport-tcp" not in transports:
        raise StepError("asterisk has no TCP transport:\n" + transports)
    endpoints = asterisk("pjsip show endpoints")
    if SIP_USER not in endpoints:
        raise StepError("asterisk has no endpoint %s:\n%s" % (SIP_USER, endpoints))
    say("asterisk is up with a TCP transport and endpoint " + SIP_USER)


def channels():
    rows = []
    for line in asterisk("core show channels concise").splitlines():
        parts = line.split("!")
        if len(parts) >= 7:
            rows.append(
                {"name": parts[0], "state": parts[4], "app": parts[5], "data": parts[6]}
            )
    return rows


def wait_channel(predicate, timeout, what):
    deadline = time.monotonic() + timeout
    while True:
        for row in channels():
            if predicate(row):
                return row
        if time.monotonic() > deadline:
            raise StepError("no asterisk channel for %s within %ss" % (what, timeout))
        time.sleep(0.5)


def wait_no_channels(timeout=20):
    deadline = time.monotonic() + timeout
    while channels():
        if time.monotonic() > deadline:
            raise StepError("asterisk channels did not end within %ss" % timeout)
        time.sleep(0.5)


def wait_call_screen_left(timeout=60):
    deadline = time.monotonic() + timeout
    last = "no dump yet"
    while True:
        try:
            nodes = dump_ui()
            if find(nodes, text="Набор", lowest=True) is not None:
                return
            last = "on screen: " + " | ".join(visible_texts(nodes))[:700]
        except StepError as error:
            last = str(error)
        if time.monotonic() > deadline:
            raise StepError(
                "the app stayed on the call screen after asterisk hung up (%ss); %s"
                % (timeout, last)
            )
        time.sleep(1)


def hang_up(name):
    asterisk("channel request hangup " + name)
    wait_no_channels()
    time.sleep(3)
    wait_call_screen_left()


def parse_nodes(raw, output=""):
    try:
        root = ET.fromstring(raw)
    except ET.ParseError:
        root = None
    if root is None or root.tag != "hierarchy":
        raise StepError(
            "uiautomator gave no XML dump; uiautomator output: %s; read: %s"
            % (output.strip()[:500], raw[:200].decode("utf-8", "replace"))
        )
    nodes = []
    for element in root.iter("node"):
        match = re.match(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", element.get("bounds", ""))
        if not match:
            continue
        x1, y1, x2, y2 = (int(value) for value in match.groups())
        if x2 <= x1 or y2 <= y1:
            continue
        nodes.append(
            {
                "text": element.get("text", ""),
                "hint": element.get("hint", ""),
                "desc": element.get("content-desc", ""),
                "cls": element.get("class", ""),
                "password": element.get("password", "") == "true",
                "box": (x1, y1, x2, y2),
            }
        )
    return nodes


def dump_ui(timeout=45):
    output = shell(
        "rm -f %s; uiautomator dump %s" % (REMOTE_DUMP, REMOTE_DUMP), timeout, check=False
    )
    done = run(["adb", "exec-out", "cat", REMOTE_DUMP], 30, check=False)
    raw = done.stdout
    if DEBUG_DIR is not None:
        redacted = raw.replace(SECRET.encode(), b"***") if SECRET else raw
        (DEBUG_DIR / "last-ui.xml").write_bytes(redacted)
    return parse_nodes(raw, "%s (cat exit %d)" % (output, done.returncode))


def center(node):
    x1, y1, x2, y2 = node["box"]
    return (x1 + x2) // 2, (y1 + y2) // 2


def inside(node, box):
    cx, cy = center(node)
    return box[0] <= cx < box[2] and box[1] <= cy < box[3]


def find(nodes, text=None, part=None, desc=None, cls=None, lowest=False, within=None):
    found = []
    for node in nodes:
        label = (node["text"] or node["hint"]).casefold()
        if not inside(node, (0, 0, WIDTH, HEIGHT)):
            continue
        if within is not None and not inside(node, within):
            continue
        if cls is not None and node["cls"] != cls:
            continue
        if text is not None and label != text.casefold():
            continue
        if part is not None and part.casefold() not in label:
            continue
        if desc is not None and node["desc"].casefold() != desc.casefold():
            continue
        found.append(node)
    if not found:
        return None
    if lowest:
        return max(found, key=lambda node: center(node)[1])
    return found[0]


def visible_texts(nodes):
    seen = []
    for node in nodes:
        for value in (node["text"], node["hint"], node["desc"]):
            value = value.replace("\n", " / ").strip()
            if value and value not in seen:
                seen.append(value)
    return seen


def swipe_inside(area, down=False):
    x1, y1, x2, y2 = area["box"]
    height = y2 - y1
    x = (x1 + x2) // 2
    start, end = y1 + height * 3 // 4, y1 + height // 4
    if down:
        start, end = end, start
    shell("input swipe %d %d %d %d 400" % (x, start, x, end), 30)
    time.sleep(1)


def dump_retry(attempts=4):
    for attempt in range(attempts):
        try:
            return dump_ui()
        except StepError:
            if attempt == attempts - 1:
                raise
            time.sleep(2)


def wait_node(timeout=30, scroll=False, **spec):
    deadline = time.monotonic() + timeout
    last = "no dump yet"
    swipes = 0
    while True:
        try:
            nodes = dump_ui()
            area = find(nodes, cls=SCROLL_CLASS) if scroll else None
            found = find(nodes, within=area["box"] if area is not None else None, **spec)
            if found is not None:
                return found
            last = "on screen: " + " | ".join(visible_texts(nodes))[:700]
            if area is not None and swipes < 4:
                swipe_inside(area)
                swipes += 1
                continue
        except StepError as error:
            last = str(error)
        if time.monotonic() > deadline:
            raise StepError("%s not found within %ss; %s" % (spec, timeout, last))
        time.sleep(1)


def tap_point(node):
    x, y = center(node)
    shell("input tap %d %d" % (x, y), 30)


def tap(timeout=30, scroll=False, **spec):
    node = wait_node(timeout, scroll, **spec)
    tap_point(node)
    time.sleep(1)
    return node


def scroll_form(to_top):
    nodes = wait_dump_with(lambda items: find(items, cls=SCROLL_CLASS))
    area = find(nodes, cls=SCROLL_CLASS)
    for _ in range(3):
        swipe_inside(area, down=to_top)


def wait_dump_with(check, timeout=30):
    deadline = time.monotonic() + timeout
    last = "no dump yet"
    while True:
        try:
            nodes = dump_ui()
            if check(nodes) is not None:
                return nodes
            last = "on screen: " + " | ".join(visible_texts(nodes))[:700]
        except StepError as error:
            last = str(error)
        if time.monotonic() > deadline:
            raise StepError("expected form element not found within %ss; %s" % (timeout, last))
        time.sleep(1)


def form_edits(nodes):
    area = find(nodes, cls=SCROLL_CLASS)
    if area is None:
        return []
    edits = [
        node for node in nodes if node["cls"] == EDIT_CLASS and inside(node, area["box"])
    ]
    return sorted(edits, key=lambda node: center(node)[1])


def pick_field(selector):
    def pick(nodes):
        return selector(form_edits(nodes))

    return pick


def type_field(selector, value):
    pick = pick_field(selector)
    nodes = wait_dump_with(pick)
    tap_point(pick(nodes))
    time.sleep(0.5)
    shell("input text " + shlex.quote(value), 30)
    time.sleep(0.5)


def field_at(index):
    return lambda edits: edits[index] if len(edits) > index else None


def password_field(edits):
    for node in edits:
        if node["password"]:
            return node
    return None


def last_field(edits):
    return edits[-1] if edits else None


def choose_option(current, option):
    tap(30, True, text=current)
    tap(20, False, text=option)
    time.sleep(1)


def png_size(data):
    if data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        raise StepError("not a PNG file")
    return struct.unpack(">II", data[16:24])


def capture(out_dir, name):
    shell("am broadcast -a com.android.systemui.demo -e command clock -e hhmm $(date +%H%M)", 60)
    time.sleep(1)
    data = run(["adb", "exec-out", "screencap", "-p"], 60).stdout
    size = png_size(data)
    if size != (WIDTH, HEIGHT):
        raise StepError("%s is %dx%d, expected %dx%d" % (name, size[0], size[1], WIDTH, HEIGHT))
    (out_dir / name).write_bytes(data)
    say("captured " + name)


def ensure_root():
    last = "adb root was not attempted"
    for _ in range(10):
        try:
            last = decode(run(["adb", "root"], 60, check=False)).strip()
            run(["adb", "wait-for-device"], 120)
            if shell("id -u", 30).strip() == "0":
                say("adbd runs as root")
                return
            last += " (id -u is not 0)"
        except StepError as error:
            last = str(error)
        time.sleep(3)
    raise StepError("adb root did not take effect: " + last)


def prepare_device():
    step("Restart adbd as root")
    ensure_root()
    wait_boot(180)
    step("Fix the screen and the system UI")
    commands = (
        "input keyevent KEYCODE_WAKEUP",
        "wm dismiss-keyguard",
        "svc power stayon true",
        "settings put global auto_time 0",
        "settings put global auto_time_zone 0",
        FIXED_DATE_COMMAND,
        "settings put global device_provisioned 1",
        "settings put secure user_setup_complete 1",
        "settings put global hide_error_dialogs 1",
        "settings put global window_animation_scale 0",
        "settings put global transition_animation_scale 0",
        "settings put global animator_duration_scale 0",
        "settings put system accelerometer_rotation 0",
        "settings put system user_rotation 0",
        "settings put secure show_ime_with_hard_keyboard 0",
        "wm size %dx%d" % (WIDTH, HEIGHT),
        "wm density 420",
        "settings put global sysui_demo_allowed 1",
        "am broadcast -a com.android.systemui.demo -e command enter",
        "am broadcast -a com.android.systemui.demo -e command clock -e hhmm 1200",
        "am broadcast -a com.android.systemui.demo -e command battery -e level 100 -e plugged false",
        "am broadcast -a com.android.systemui.demo -e command network -e wifi show -e level 4 -e fully true",
        "am broadcast -a com.android.systemui.demo -e command network -e mobile hide",
        "am broadcast -a com.android.systemui.demo -e command notifications -e visible false",
    )
    for command in commands:
        shell(command, 60)
    size = shell("wm size").strip()
    density = shell("wm density").strip()
    say(size + " | " + density)
    if "%dx%d" % (WIDTH, HEIGHT) not in size:
        raise StepError("the screen is not %dx%d: %s" % (WIDTH, HEIGHT, size))


def install_app(apk):
    step("Install the APK with all permissions granted")
    run(["adb", "install", "-g", "-r", str(apk)], 400)
    if PACKAGE not in shell("pm list packages " + PACKAGE):
        raise StepError(PACKAGE + " is not installed")
    shell("am force-stop " + PACKAGE)


def seed_contacts():
    step("Write contacts and favourites into the app preferences")
    contacts = {
        number: {"name": name, "star": star} for number, name, star in CONTACTS
    }
    value = escape(json.dumps(contacts, ensure_ascii=False, separators=(",", ":")))
    xml = (
        "<?xml version='1.0' encoding='utf-8' standalone='yes' ?>\n"
        "<map>\n"
        '    <string name="contacts">%s</string>\n'
        "</map>\n" % value
    )
    work = Path(tempfile.mkdtemp(prefix="prefs."))
    try:
        local = work / "local.xml"
        local.write_text(xml, encoding="utf-8")
        run(["adb", "push", str(local), "/data/local/tmp/local.xml"], 60)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    uid = shell("stat -c %%u %s" % DATA_DIR).strip()
    context_line = shell("ls -dZ " + DATA_DIR)
    context = re.search(r"u:object_r:\S+", context_line)
    if not uid.isdigit() or context is None:
        raise StepError("cannot read owner and context of %s: %r %r" % (DATA_DIR, uid, context_line))
    prefs = DATA_DIR + "/shared_prefs"
    target = prefs + "/local.xml"
    shell(
        "mkdir -p %(p)s && cp /data/local/tmp/local.xml %(t)s && rm /data/local/tmp/local.xml"
        " && chown %(u)s:%(u)s %(p)s %(t)s && chmod 771 %(p)s && chmod 660 %(t)s"
        " && chcon %(c)s %(p)s %(t)s" % {"p": prefs, "t": target, "u": uid, "c": context.group(0)}
    )
    say(shell("ls -lZ %s %s" % (prefs, target)).strip())


def launch_app():
    step("Start the app")
    shell("am start -W -n " + ACTIVITY, 120)
    wait_node(120, text="Введите номер")


def add_account(password):
    step("Add the SIP account through the app dialog")
    tap(30, text="＋  Аккаунт")
    scroll_form(to_top=True)
    type_field(field_at(0), LINE_NAME)
    type_field(field_at(1), SIP_USER)
    type_field(field_at(2), SIP_HOST)
    type_field(password_field, password)
    scroll_form(to_top=False)
    type_field(last_field, SIP_PORT)
    choose_option("tls", "tcp")
    choose_option("required", "off")
    tap(30, text="Сохранить")
    step("Wait for the line to register")
    deadline = time.monotonic() + 120
    last = "no dump yet"
    while True:
        try:
            nodes = dump_ui()
            if find(nodes, part="Ошибка регистрации") is not None:
                raise StepError("the app reports a registration failure")
            if find(nodes, part="  ·  Подключено") is not None:
                break
            last = " | ".join(visible_texts(nodes))[:700]
        except StepError as error:
            if "registration failure" in str(error):
                raise
            last = str(error)
        if time.monotonic() > deadline:
            raise StepError("the line did not register: " + last)
        time.sleep(2)
    contacts = asterisk("pjsip show contacts")
    if not re.search(r"Contact:\s+%s/" % SIP_USER, contacts):
        raise StepError("the app shows a registered line but asterisk has no contact:\n" + contacts)
    say("the line is registered in the app and in asterisk")


def open_pad():
    tap(30, text="Набор", lowest=True)
    wait_node(30, text="Введите номер")


def type_number(number):
    nodes = dump_retry()
    keys = {digit: find(nodes, text=digit, lowest=True) for digit in set(number)}
    for digit, node in keys.items():
        if node is None:
            raise StepError("no pad key " + digit)
    for digit in number:
        tap_point(keys[digit])
        time.sleep(0.5)
    wait_node(20, text=number)


def clear_number(count):
    node = wait_node(20, text="C")
    for _ in range(count):
        tap_point(node)
        time.sleep(0.5)
    wait_node(20, text="Введите номер")


def place_call(number):
    open_pad()
    type_number(number)
    tap(20, text="Вызов")
    return wait_channel(
        lambda row: row["name"].startswith("PJSIP/%s-" % SIP_USER) and row["state"] == "Up",
        45,
        "the call to " + number,
    )


def outgoing_call(number, talk_seconds, out_dir=None, shot=None):
    step("Outgoing call to " + number)
    row = place_call(number)
    time.sleep(talk_seconds)
    if shot is not None:
        capture(out_dir, shot)
    hang_up(row["name"])


def incoming_call(out_dir, shot):
    step("Incoming call from 601, cancelled before answering")
    origin = subprocess.Popen(
        ["sudo", "asterisk", "-rx", "channel originate PJSIP/%s application Wait 120" % SIP_USER],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        row = wait_channel(
            lambda item: item["name"].startswith("PJSIP/%s-" % SIP_USER), 30, "the incoming call"
        )
        time.sleep(3)
        capture(out_dir, shot)
        wait_node(30, text="Входящий вызов")
        hang_up(row["name"])
    finally:
        try:
            origin.wait(timeout=30)
        except subprocess.TimeoutExpired:
            origin.kill()
            origin.wait()
            say("the asterisk originate client had to be killed")


def show_tab(out_dir, tab, expect, shot):
    tap(30, text=tab, lowest=True)
    wait_node(30, part=expect)
    time.sleep(2)
    capture(out_dir, shot)


def capture_all(out_dir, password, apk):
    prepare_device()
    install_app(apk)
    seed_contacts()
    launch_app()
    add_account(password)
    step("Dial pad with a number that matches a contact")
    open_pad()
    wait_node(30, part="🟢  Hail")
    type_number("601")
    wait_node(20, part="Анна Соколова")
    time.sleep(1)
    capture(out_dir, "01-dial-pad.png")
    clear_number(3)
    outgoing_call("603", 3)
    outgoing_call("602", 3)
    outgoing_call("605", 3)
    outgoing_call("600", 8, out_dir, "02-call.png")
    incoming_call(out_dir, "03-incoming-call.png")
    step("Recent calls")
    tap(30, text="Недавние", lowest=True)
    wait_node(30, part="Пропущенный")
    wait_node(30, part="Исходящий")
    time.sleep(2)
    capture(out_dir, "04-recent.png")
    step("Contacts")
    show_tab(out_dir, "Контакты", "Анна Соколова", "05-contacts.png")
    step("Favourites")
    show_tab(out_dir, "Избранное", "Эхо-тест", "06-favourites.png")
    step("Accounts")
    tap(30, desc="Настройки")
    wait_node(30, part="  ·  Подключено")
    time.sleep(2)
    capture(out_dir, "07-accounts.png")


def verify_files(out_dir):
    step("Check the PNG files")
    files = sorted(out_dir.glob("*.png"))
    if not files or len(files) > MAX_FILES:
        raise StepError("expected 1 to %d PNG files, found %d" % (MAX_FILES, len(files)))
    for path in files:
        data = path.read_bytes()
        width, height = png_size(data)
        say("%s  %d bytes  %dx%d" % (path.name, len(data), width, height))
        if (width, height) != (WIDTH, HEIGHT):
            raise StepError("%s is %dx%d, expected %dx%d" % (path.name, width, height, WIDTH, HEIGHT))


def sip_trace(text, limit=80):
    blocks = []
    current = None
    for line in text.splitlines():
        if SIP_MARKER.search(line):
            current = {"marker": line, "lines": []}
            blocks.append(current)
        elif current is not None:
            if not line.strip() or LOG_PREFIX.match(line):
                current = None
            else:
                current["lines"].append(line)
    out = []
    for block in blocks:
        lines = block["lines"]
        out.append(block["marker"])
        if not lines:
            continue
        out.append(lines[0])
        is_bye = lines[0].startswith("BYE ") or any(BYE_CSEQ.match(item.strip()) for item in lines)
        if is_bye:
            out.extend(item for item in lines[1:] if BYE_HEADER.match(item.strip()))
    kept = [item for item in out if not SIP_SECRET_HEADER.match(item.strip())]
    return "\n".join(kept[-limit:])


def diagnose_item(title, action):
    say("-- " + title)
    try:
        say(action())
    except Exception as error:
        say("unavailable: %s" % error)


def diagnose():
    say("---- diagnostics")
    say("-- visible UI texts")
    try:
        say(" | ".join(visible_texts(dump_ui(30))))
    except Exception as error:
        say("unavailable (a call on screen keeps the UI busy): %s" % error)
    say("-- logcat tail, filtered")
    try:
        log = decode(run(["adb", "logcat", "-d", "-t", "4000"], 60))
        pattern = re.compile(r"hail|globalart|AndroidRuntime|FATAL|SIGSEGV|ndk_translation|houdini", re.I)
        lines = [line for line in log.splitlines() if pattern.search(line)]
        say("\n".join(lines[-80:]))
    except Exception as error:
        say("unavailable: %s" % error)
    diagnose_item("app log directory", lambda: shell("ls -la " + APP_LOG_DIR, 60))
    diagnose_item("app log tail", lambda: shell("tail -n 150 " + APP_LOG, 60))
    say("-- abi list")
    try:
        say(shell("getprop ro.product.cpu.abilist").strip())
    except Exception as error:
        say("unavailable: %s" % error)
    for title, command in (
        ("asterisk contacts", "pjsip show contacts"),
        ("asterisk endpoints", "pjsip show endpoints"),
        ("asterisk channels", "core show channels verbose"),
    ):
        say("-- " + title)
        try:
            say(asterisk(command))
        except Exception as error:
            say("unavailable: %s" % error)
    diagnose_item(
        "asterisk SIP trace",
        lambda: sip_trace(decode(run(["sudo", "cat", ASTERISK_LOG], 60))),
    )
    try:
        data = run(["adb", "exec-out", "screencap", "-p"], 60).stdout
        (DEBUG_DIR / "failure-screen.png").write_bytes(data)
    except Exception as error:
        say("no failure screenshot: %s" % error)


def main():
    global SECRET, DEBUG_DIR
    parser = argparse.ArgumentParser()
    parser.add_argument("--apk", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--debug", required=True)
    args = parser.parse_args()
    out_dir = Path(args.out)
    DEBUG_DIR = Path(args.debug)
    out_dir.mkdir(parents=True, exist_ok=True)
    DEBUG_DIR.mkdir(parents=True, exist_ok=True)
    password = secrets.token_hex(16)
    SECRET = password
    print("::add-mask::" + password, flush=True)
    try:
        step("Configure the throwaway SIP server")
        setup_asterisk(password)
        capture_all(out_dir, password, Path(args.apk))
        verify_files(out_dir)
    except Exception as error:
        say("FAILED: %s: %s" % (type(error).__name__, error))
        diagnose()
        return 1
    say("done")
    return 0


if __name__ == "__main__":
    sys.exit(main())
