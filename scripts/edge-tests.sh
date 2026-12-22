#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
interop="$repo/interop"
generated="$interop/.generated"
network="hail-interop_lab"
edge="hail-interop-edge"
edge_db="hail-interop-edge-db"
edge_pbx="hail-interop-edge-pbx"
edge_image="localhost/hail-edge:lab"
sipp_image="hail-interop-sipp:local"
edge_domain="edge.lab"
pbx_domain="edge-pbx.lab"
account_domain="pbx.invalid"
pbx_user="1002"
pbx_realm="asterisk.lab"
pbx_password="test-1002"
pbx_user_y="1003"
pbx_password_y="test-1003"
pbx_line='(^|\] )'
long_call_seconds=45
connections_per_ip=64
wait_seconds="${EDGE_WAIT_SECONDS:-420}"
step_seconds="${EDGE_STEP_SECONDS:-30}"
report_dir="${EDGE_REPORT_DIR:-$generated/edge-report}"
export PODMAN_COMPOSE_WARNING_LOGS=false

. "$repo/scripts/lab-lock.sh"
owned_file="$state_dir/owned-edge"
secrets_dir="$state_dir/edge-secrets"
sipp_secrets="$secrets_dir/sipp"
step_trace="$secrets_dir/step-trace"
PS4='+ ${FUNCNAME[0]:-main}:${LINENO}: '
export HAIL_EDGE_LAB_SECRETS="$secrets_dir"

org_id="0e1d0000-0000-4000-8000-000000000001"
user_id="0e1d0000-0000-4000-8000-000000000002"
server_id="0e1d0000-0000-4000-8000-000000000003"
account_id="0e1d0000-0000-4000-8000-000000000004"
group_user_id="0e1d0000-0000-4000-8000-000000000005"
group_id="0e1d0000-0000-4000-8000-000000000006"
user_assignment_id="0e1d0000-0000-4000-8000-000000000007"
group_assignment_id="0e1d0000-0000-4000-8000-000000000008"
account_y_id="0e1d0000-0000-4000-8000-000000000009"
y_assignment_id="0e1d0000-0000-4000-8000-00000000000a"
y_device_id="0e1d0000-0000-4000-8000-000000000091"
group_device_prefix="0e1d0000-0000-4000-8000-0000000071"
lines=(a b c d e)
group_lines=(g01 g02 g03 g04 g05 g06 g07 g08 g09 g10 g11 g12 g13)
tls=(-t l1 -tls_ca /certs/ca.pem -tls_cert /certs/client/cert.pem -tls_key /certs/client/key.pem)
db_frozen_limit=10
calls_per_account=8
digest_failures_block=20
digest_attempts=25
pbx_ip=""
db_ip=""
edge_ip=""
rpc_response=""
logs_saved=0
failed_steps=()

read -r -d '' probe_py <<'PROBE' || true
import datetime, hashlib, re, select, signal, socket, ssl, sys, time, uuid

def rid():
    return uuid.uuid4().hex[:12]

def md5(data):
    return hashlib.md5(data).hexdigest()

def header(head, name):
    found = re.search(r"(?im)^%s:\s*(.*)$" % name, head)
    return found.group(1).strip() if found else ""

def utc():
    return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="milliseconds")

def bindings(head):
    found = []
    for value in re.findall(r"(?im)^(?:contact|m):\s*(.*)$", head):
        part, depth, quoted = "", 0, False
        for char in value:
            if char == '"':
                quoted = not quoted
            elif not quoted and char == "<":
                depth += 1
            elif not quoted and char == ">":
                depth -= 1
            if char == "," and not quoted and depth == 0:
                found.append(part.strip())
                part = ""
            else:
                part += char
        if part.strip():
            found.append(part.strip())
    return found

def own_binding(conn):
    return 'received="sip:%s:%d;transport=tls"' % (conn.ip, conn.port)

def options_text(host, transport, ip, port):
    return ("OPTIONS sip:%s SIP/2.0\nVia: SIP/2.0/%s %s:%d;branch=z9hG4bK%s;rport\nMax-Forwards: 70\n"
            "From: <sip:probe@%s>;tag=%s\nTo: <sip:%s>\nCall-ID: %s\nCSeq: 1 OPTIONS\nContent-Length: 0\n\n"
            % (host, transport, ip, port, rid(), host, rid(), host, rid()))

class Tls:
    def __init__(self, host):
        ctx = ssl.create_default_context()
        ctx.check_hostname = False
        ctx.verify_mode = ssl.CERT_NONE
        raw = socket.create_connection((host, 5061), 10)
        self.ip, self.port = raw.getsockname()[:2]
        self.sock = ctx.wrap_socket(raw, server_hostname=host)
        self.sock.settimeout(10)
        self.buf = b""

    def send(self, text):
        self.sock.sendall(text.replace("\n", "\r\n").encode())

    def message(self, timeout):
        deadline = time.time() + timeout
        while True:
            end = self.buf.find(b"\r\n\r\n")
            if end >= 0:
                head = self.buf[:end].decode(errors="replace")
                length = re.search(r"(?im)^content-length:\s*(\d+)", head)
                size = int(length.group(1)) if length else 0
                if len(self.buf) >= end + 4 + size:
                    self.buf = self.buf[end + 4 + size:]
                    return head
            left = deadline - time.time()
            if left <= 0:
                return ""
            self.sock.settimeout(left)
            try:
                data = self.sock.recv(65536)
            except (socket.timeout, ssl.SSLError):
                return ""
            if not data:
                return ""
            self.buf += data

    def final(self, timeout=10):
        deadline = time.time() + timeout
        while True:
            head = self.message(max(0.1, deadline - time.time()))
            if not head or not head.startswith("SIP/2.0 1"):
                return head

class Tcp(Tls):
    def __init__(self, host):
        self.sock = socket.create_connection((host, 5060), 10)
        self.ip, self.port = self.sock.getsockname()[:2]
        self.sock.settimeout(10)
        self.buf = b""

def plain_final(host, transport, build):
    if transport == "tcp":
        conn = Tcp(host)
        conn.send(build("TCP", conn.ip, conn.port))
        answer = conn.final(3).split("\r\n")[0]
        conn.sock.close()
        return answer or "no reply"
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.connect((socket.gethostbyname(host), 5060))
    own, port = sock.getsockname()[:2]
    sock.send(build("UDP", own, port).replace("\n", "\r\n").encode())
    deadline = time.time() + 3
    while True:
        sock.settimeout(max(0.1, deadline - time.time()))
        try:
            answer = sock.recv(65535).split(b"\r\n")[0].decode(errors="replace")
        except socket.timeout:
            return "no reply"
        if not answer.startswith("SIP/2.0 1"):
            return answer

def csv_name(csv):
    return csv.rsplit("/", 1)[-1].rsplit(".", 1)[0]

def sdp(ip, port=40000):
    return ("v=0\no=probe 1 1 IN IP4 %s\ns=-\nc=IN IP4 %s\nt=0 0\nm=audio %d RTP/AVP 0\na=rtpmap:0 PCMU/8000\n"
            % (ip, ip, port))

def answered(head):
    target = re.search(r"<([^>]+)>", header(head, "Contact")).group(1)
    routes = ", ".join(reversed([entry.strip() for entry in re.findall(r"(?im)^record-route:\s*(.*)$", head)]))
    return target, routes, header(head, "To")

def in_call(method, transport, ip, port, dialog, user, host, tag, call, cseq, extra=""):
    target, routes, to = dialog
    return ("%s %s SIP/2.0\nVia: SIP/2.0/%s %s:%d;branch=z9hG4bK%s;rport\nRoute: %s\nMax-Forwards: 70\n"
            "From: <sip:%s@%s>;tag=%s\nTo: %s\nCall-ID: %s\nCSeq: %d %s\n%sContent-Length: 0\n\n"
            % (method, target, transport, ip, port, rid(), routes, user, host, tag, to, call, cseq, method, extra))

def digest_with_domain(host, line, method, ha1, pair=False):
    conn = Tls(host)
    call = rid()
    if method == "REGISTER":
        ruri, to, field, challenge = "sip:%s" % host, "<sip:%s@%s>" % (line, host), "Authorization", "WWW-Authenticate"
    else:
        ruri, to, field, challenge = "sip:9198@%s" % host, "<sip:9198@%s>" % host, "Proxy-Authorization", "Proxy-Authenticate"

    def message(cseq, extra=""):
        return ("%s %s SIP/2.0\nVia: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\nMax-Forwards: 70\n"
                "From: <sip:%s@%s>;tag=%s\nTo: %s\nCall-ID: %s\nCSeq: %d %s\n"
                "Contact: <sip:%s@%s:%d;transport=tls>\n%sContent-Length: 0\n\n"
                % (method, ruri, conn.ip, conn.port, rid(), line, host, call[:8], to, call, cseq, method,
                   line, conn.ip, conn.port, extra))

    conn.send(message(1))
    nonce = re.search(r'nonce="([^"]+)"', header(conn.final(), challenge))
    if not nonce:
        return "no challenge"
    ha2 = md5(("%s:%s" % (method, ruri)).encode())
    answer = md5(ha1 + (":%s:00000001:probe:auth:%s" % (nonce.group(1), ha2)).encode())
    credentials = ('%s: Digest username="%s@%s", realm="%s", nonce="%s", uri="%s", response="%s", '
                   'algorithm=MD5, cnonce="probe", qop=auth, nc=00000001\n'
                   % (field, line, host, host, nonce.group(1), ruri, answer))
    if pair:
        other = "Proxy-Authorization" if field == "Authorization" else "Authorization"
        credentials += ('%s: Digest username="%s", realm="%s", nonce="%s", uri="%s", response="%s", '
                        'algorithm=MD5, cnonce="probe", qop=auth, nc=00000001\n'
                        % (other, line, host, nonce.group(1), ruri, "0" * 32))
    conn.send(message(2, credentials))
    return conn.final().split("\r\n")[0]

def line_credentials(csv):
    user, password = open(csv).read().splitlines()[1].split(";")[:2]
    return user, password

def authorised(conn, build, user, host, ha1, method, ruri, log=None):
    field, challenge = ("Authorization", "WWW-Authenticate") if method == "REGISTER" else ("Proxy-Authorization", "Proxy-Authenticate")
    log = log or (lambda event: None)
    log("%s without credentials sent" % method)
    conn.send(build(1, ""))
    head = conn.final()
    log("got %r" % head.split("\r\n")[0])
    if not head.startswith(("SIP/2.0 401", "SIP/2.0 407")):
        return head
    nonce = re.search(r'nonce="([^"]+)"', header(head, challenge))
    if not nonce:
        return head
    ha2 = md5(("%s:%s" % (method, ruri)).encode())
    answer = md5((ha1 + ":%s:00000001:probe:auth:%s" % (nonce.group(1), ha2)).encode())
    log("%s with a digest sent" % method)
    conn.send(build(2, '%s: Digest username="%s", realm="%s", nonce="%s", uri="%s", response="%s", '
                       'algorithm=MD5, cnonce="probe", qop=auth, nc=00000001\n'
                       % (field, user, host, nonce.group(1), ruri, answer)))
    head = conn.final()
    log("got %r" % head.split("\r\n")[0])
    return head

def line_register(conn, host, user, ha1, contact, to_host=None, from_host=None, log=None):
    call = rid()
    ruri = "sip:%s" % host

    def build(cseq, extra):
        return ("REGISTER %s SIP/2.0\nVia: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\nMax-Forwards: 70\n"
                "From: <sip:%s@%s>;tag=%s\nTo: <sip:%s@%s>\nCall-ID: %s\nCSeq: %d REGISTER\nContact: %s\n%sContent-Length: 0\n\n"
                % (ruri, conn.ip, conn.port, rid(), user, from_host or host, call[:8], user, to_host or host, call, cseq,
                   contact, extra))

    return authorised(conn, build, user, host, ha1, "REGISTER", ruri, log)

def line_ha1(csv, host):
    user, password = line_credentials(csv)
    return user, md5(("%s:%s:%s" % (user, host, password)).encode())

def line_invite(conn, host, user, ha1, callee, contact, body="", headers="", sender=None):
    call, tag = rid(), rid()
    ruri = "sip:%s@%s" % (callee, host)
    sender = sender or "<sip:%s@%s>" % (user, host)

    def build(cseq, extra):
        kind = "Content-Type: application/sdp\n" if body else ""
        return ("INVITE %s SIP/2.0\nVia: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\nMax-Forwards: 70\n"
                "From: %s;tag=%s\nTo: <%s>\nCall-ID: %s\nCSeq: %d INVITE\nContact: %s\n%s%s%sContent-Length: %d\n\n%s"
                % (ruri, conn.ip, conn.port, rid(), sender, tag, ruri, call, cseq, contact, headers, extra, kind,
                   len(body.replace("\n", "\r\n")), body))

    return authorised(conn, build, user, host, ha1, "INVITE", ruri), call, tag

def client_register(conn, host, user, ha1):
    call = rid()
    ruri = "sip:%s:5061;transport=tls" % host

    def build(cseq, extra):
        return ("REGISTER %s SIP/2.0\nVia: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\n"
                "Route: <sip:%s:5061;transport=tls;lr>\nMax-Forwards: 70\n"
                "To: <sip:%s@%s:5061;transport=tls>\nFrom: <sip:%s@%s:5061;transport=tls>;tag=%s\n"
                "Call-ID: %s\nCSeq: %d REGISTER\nUser-Agent: baresip v4.13.0 (x86_64/linux)\n"
                "Allow: INVITE,ACK,BYE,CANCEL,OPTIONS,NOTIFY,SUBSCRIBE,INFO,MESSAGE,UPDATE,REFER\n"
                "Contact: <sip:%s@%s:%d;transport=tls>;expires=600\n%sContent-Length: 0\n\n"
                % (ruri, conn.ip, conn.port, rid(), host, user, host, user, host, call[:8], call, cseq,
                   user, conn.ip, conn.port, extra))

    return authorised(conn, build, user, host, ha1, "REGISTER", ruri)

def contact_rules(host, csv):
    user, password = line_credentials(csv)
    ha1 = md5(("%s:%s:%s" % (user, host, password)).encode())
    nul = "\x00"
    plain = "<sip:%s@{ip}:{port};transport=tls>" % user
    received = ';received="sip:{ip}:1;transport=tls"'
    smuggled = "X-Foo: x\rContact: <sip:%s@{ip}:1;transport=tls;alias={ip}~1~3>\n" % user
    identity = "X-Foo: x\rP-Asserted-Identity: <sip:+4930123@evil.example>\n"
    cases = (
        ("NUL in a parameter before received", "REGISTER", plain + ";x=" + nul + received, None, "", "400"),
        ("NUL in the URI before >;received", "REGISTER", plain[:-1] + nul + ">" + received, None, "", "400"),
        ("NUL at the start of the Contact", "REGISTER", nul + plain + received, None, "", "400"),
        ("NUL right before ;received", "REGISTER", plain + nul + received, None, "", "400"),
        ("NUL before an alias in an INVITE Contact", "INVITE", plain + nul + ";alias={ip}~1~3", None, "", "400"),
        ("bare CR before a second Contact with an alias", "INVITE", plain, None, smuggled, "400"),
        ("bare CR before P-Asserted-Identity", "INVITE", plain, None, identity, "400"),
        ("To domain other.example", "REGISTER", plain, ("other.example", None), "", "403"),
        ("From domain other.example", "REGISTER", plain, (None, "other.example"), "", "403"),
        ("To and From domain in upper case", "REGISTER", plain, (host.upper(), host.upper()), "", "200"),
        ("two contacts in one header", "REGISTER", plain + ", " + plain.replace("{port}", "1"), None, "", "400"),
        ("quoted received", "REGISTER", plain + ";expires=300" + received, None, "", "canonical"),
        ("upper-case RECEIVED with spaces", "REGISTER", plain + ' ; RECEIVED = "sip:{ip}:1"', None, "", "canonical"),
        ("alias in the URI", "REGISTER", plain[:-1] + ";alias={ip}~1~3>", None, "", "canonical"),
        ("received in the display name", "REGISTER", '"a;received=b" ' + plain, None, "", "canonical"),
        ("plain", "REGISTER", plain, None, "", "canonical"),
        ("Hail client shape: port 5061 in To, From and request URI, Route, Allow, expires=600, no Expires", "CLIENT", "", None, "", "expires=600"),
    )
    results = []
    for label, method, contact, domains, headers, expected in cases:
        conn = Tls(host)
        value = contact.format(ip=conn.ip, port=conn.port)
        if method == "REGISTER":
            to_host, from_host = domains or (None, None)
            head = line_register(conn, host, user, ha1, value, to_host, from_host)
        elif method == "CLIENT":
            head = client_register(conn, host, user, ha1)
        else:
            head = line_invite(conn, host, user, ha1, "9198", value, headers=headers.format(ip=conn.ip))[0]
        status = head.split("\r\n")[0]
        if expected in ("expires=600", "canonical"):
            bound = bindings(head)
            mine = [entry for entry in bound if own_binding(conn) in entry]
            ok = status.startswith("SIP/2.0 200") and len(bound) <= 2 and len(mine) == 1
            if ok and expected == "expires=600":
                ok = bool(re.search(r";expires=600(;|$)", mine[0])) and ":%d;" % conn.port in mine[0]
            elif ok:
                ok = "alias" not in mine[0].lower() and mine[0].lower().count("received") == 1
            status = "%s, bound %s" % (status, [entry.replace(user, "<line>") for entry in bound])
        else:
            ok = status.startswith("SIP/2.0 " + expected)
        results.append((label, method, status, ok))
        conn.sock.close()
    return results

def in_dialog(host, csv, callee, pbx, port):
    user, password = line_credentials(csv)
    ha1 = md5(("%s:%s:%s" % (user, host, password)).encode())
    conn = Tls(host)
    contact = "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)
    sdp = ("v=0\no=probe 1 1 IN IP4 %s\ns=-\nc=IN IP4 %s\nt=0 0\nm=audio 40000 RTP/AVP 0\na=rtpmap:0 PCMU/8000\n"
           % (conn.ip, conn.ip))
    head, call, tag = line_invite(conn, host, user, ha1, callee, contact, sdp)
    if not head.startswith("SIP/2.0 200"):
        return ["INVITE: %s" % head.split("\r\n")[0]], False
    target = re.search(r"<([^>]+)>", header(head, "Contact")).group(1)
    routes = ", ".join(reversed([entry.strip() for entry in re.findall(r"(?im)^record-route:\s*(.*)$", head)]))
    to = header(head, "To")
    cseq = [2]

    def request(method, ruri, extra=""):
        if method != "ACK":
            cseq[0] += 1
        conn.send("%s %s SIP/2.0\nVia: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\nRoute: %s\nMax-Forwards: 70\n"
                  "From: <sip:%s@%s>;tag=%s\nTo: %s\nCall-ID: %s\nCSeq: %d %s\n%sContent-Length: 0\n\n"
                  % (method, ruri, conn.ip, conn.port, rid(), routes, user, host, tag, to, call, cseq[0], method, extra))
        return "" if method == "ACK" else conn.final().split("\r\n")[0]

    request("ACK", target)
    results = [
        ("INFO with a NUL in its Contact", request("INFO", target, "Contact: %s\x00;alias=%s~1~3\n" % (contact, conn.ip)), "400"),
        ("INFO to sip:probe@%s:%s" % (pbx, port), request("INFO", "sip:probe@%s:%s" % (pbx, port)), "2"),
        ("INFO to sip:probe@%s:%s;transport=tcp" % (pbx, port), request("INFO", "sip:probe@%s:%s;transport=tcp" % (pbx, port)), "2"),
        ("INFO to the PBX Contact", request("INFO", target), "2"),
        ("BYE", request("BYE", target), "2"),
    ]
    lines = ["%s: %s" % (label, status) for label, status, _ in results]
    return lines, all(status.startswith("SIP/2.0 " + expected) for _, status, expected in results)

def listen(address, port):
    udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    udp.bind((address, port))
    tcp = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    tcp.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    tcp.bind((address, port))
    tcp.listen(8)
    print("ready", flush=True)
    sockets = [udp, tcp]
    peers = {}
    try:
        while True:
            for ready in select.select(sockets, [], [], 1)[0]:
                if ready is udp:
                    data, peer = udp.recvfrom(65535)
                    print("packet udp from %s:%d: %r" % (peer[0], peer[1], data[:80]), flush=True)
                elif ready is tcp:
                    client, peer = tcp.accept()
                    print("packet tcp connection from %s:%d" % peer, flush=True)
                    sockets.append(client)
                    peers[client] = peer
                else:
                    data = ready.recv(65535)
                    if not data:
                        sockets.remove(ready)
                        ready.close()
                    else:
                        print("packet tcp data from %s:%d: %r" % (peers[ready][0], peers[ready][1], data[:80]), flush=True)
    except KeyboardInterrupt:
        print("done", flush=True)

def knock(address, port):
    udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    udp.sendto(b"knock", (address, port))
    tcp = socket.create_connection((address, port), 5)
    tcp.sendall(b"knock")
    time.sleep(0.5)
    tcp.close()
    udp.close()

def raw_replies(host, csv, seconds):
    user, password = line_credentials(csv)
    ha1 = md5(("%s:%s:%s" % (user, host, password)).encode())
    conn = Tls(host)
    contact = "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)
    status = line_register(conn, host, user, ha1, contact).split("\r\n")[0]
    print("REGISTER: %s" % status, flush=True)
    if not status.startswith("SIP/2.0 200"):
        return False
    invite = conn.message(seconds)
    if not invite.startswith("INVITE "):
        print("no INVITE within %d s: %r" % (seconds, invite.split("\r\n")[0]))
        return False
    print("INVITE: %s" % invite.split("\r\n")[0], flush=True)
    copied = [line.strip() for line in re.findall(r"(?im)^(?:via|record-route):.*$", invite)]
    answered, refused = rid(), rid()

    def reply(code, tag, extra):
        conn.send("SIP/2.0 %s\n%s\nFrom: %s\nTo: %s;tag=%s\nCall-ID: %s\nCSeq: %s\n%sContent-Length: 0\n\n" % (
            code, "\n".join(copied), header(invite, "From"), header(invite, "To"), tag, header(invite, "Call-ID"),
            header(invite, "CSeq"), extra))

    smuggled = "X-Foo: x\rContact: <sip:%s@%s:1;transport=tls;alias=%s~1~3>\nContact: %s\n" % (user, conn.ip, conn.ip, contact)
    identity = "X-Foo: x\rP-Asserted-Identity: <sip:+4930123@evil.example>\nContact: %s\n" % contact
    for code, extra in (("180 Ringing", "Contact: \x00%s;alias=%s~1~3\n" % (contact, conn.ip)),
                        ("200 OK", "Contact: \x00%s;alias=%s~1~3\n" % (contact, conn.ip)),
                        ("180 Ringing", smuggled), ("200 OK", smuggled), ("200 OK", identity)):
        reply(code, answered, extra)
        time.sleep(0.5)
    reply("503 Service Unavailable", refused, "")
    later = []
    deadline = time.time() + 4
    while time.time() < deadline:
        head = conn.message(max(0.1, deadline - time.time()))
        if head:
            later.append((head.split("\r\n")[0], header(head, "To")))
    print("after the replies the line got: %s" % [line for line, _ in later])
    return bool(later) and all(line.startswith("ACK ") and to.endswith("tag=" + refused) for line, to in later)

def alias_bye(host, csv, seconds):
    user, password = line_credentials(csv)
    ha1 = md5(("%s:%s:%s" % (user, host, password)).encode())
    conn = Tls(host)
    contact = "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)
    status = line_register(conn, host, user, ha1, contact).split("\r\n")[0]
    print("REGISTER: %s" % status, flush=True)
    if not status.startswith("SIP/2.0 200"):
        return False
    victim = Tls(host)
    victim.send("OPTIONS sip:%s SIP/2.0\nVia: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\nMax-Forwards: 70\n"
                "From: <sip:probe@%s>;tag=%s\nTo: <sip:%s>\nCall-ID: %s\nCSeq: 1 OPTIONS\nContent-Length: 0\n\n"
                % (host, victim.ip, victim.port, rid(), host, rid(), host, rid()))
    alive = victim.final().split("\r\n")[0] or "no reply"
    print("victim connection: %s" % alive, flush=True)
    print("victim uri sip:probe@%s:%d;transport=tls;alias=%s~%d~3" % (victim.ip, victim.port, victim.ip, victim.port), flush=True)
    print("ready", flush=True)
    invite = conn.message(seconds)
    if not invite.startswith("INVITE "):
        print("no INVITE within %d s: %r" % (seconds, invite.split("\r\n")[0]))
        return False
    copied = [line.strip() for line in re.findall(r"(?im)^(?:via|record-route):.*$", invite)]
    conn.send("SIP/2.0 200 OK\n%s\nFrom: %s\nTo: %s;tag=%s\nCall-ID: %s\nCSeq: %s\nContact: %s\nContent-Length: 0\n\n" % (
        "\n".join(copied), header(invite, "From"), header(invite, "To"), rid(), header(invite, "Call-ID"),
        header(invite, "CSeq"), contact))
    own, other = [], []
    deadline = time.time() + seconds
    while time.time() < deadline and not any(line.startswith("BYE ") for line in own):
        head = conn.message(0.5)
        if head:
            own.append(head.split("\r\n")[0])
            if head.startswith("BYE "):
                conn.send("SIP/2.0 200 OK\n%s\nFrom: %s\nTo: %s\nCall-ID: %s\nCSeq: %s\nContent-Length: 0\n\n" % (
                    "\n".join(line.strip() for line in re.findall(r"(?im)^via:.*$", head)), header(head, "From"),
                    header(head, "To"), header(head, "Call-ID"), header(head, "CSeq")))
        head = victim.message(0.1)
        if head:
            other.append(head.split("\r\n")[0])
    deadline = time.time() + 2
    while time.time() < deadline:
        head = victim.message(0.5)
        if head:
            other.append(head.split("\r\n")[0])
    print("the dialog's own line got: %s" % own)
    print("the other connection got: %s" % other)
    return alive.startswith("SIP/2.0 200") and any(line.startswith("BYE ") for line in own) and not other

def db_frozen(host, csv, limit):
    user, ha1 = line_ha1(csv, host)
    conn = Tls(host)
    contact = "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)
    started = time.time()

    def log(event):
        print("%s +%.2f s %s" % (utc(), time.time() - started, event), flush=True)

    head = line_register(conn, host, user, ha1, contact, log=log)
    took = time.time() - started
    status = head.split("\r\n")[0]
    retry = header(head, "Retry-After")
    print("REGISTER with a digest: %s, Retry-After %r, %.1f s, limit %.1f s" % (status, retry, took, limit))
    other = Tls(host)
    started = time.time()
    other.send(options_text(host, "TLS", other.ip, other.port))
    answer = other.final().split("\r\n")[0]
    print("%s another TLS client's OPTIONS: %s, %.1f s" % (utc(), answer, time.time() - started))
    return status.startswith("SIP/2.0 503") and retry == "30" and took <= limit and answer.startswith("SIP/2.0 200")

def contact_shapes(host, csv):
    user, ha1 = line_ha1(csv, host)
    results = []
    plain = "<sip:%s@{ip}:{port};transport=tls>" % user
    long_host = ".".join(["a" * 63] * 3 + ["a" * 62])
    cases = (
        ("Contact without a user part", "<sip:{ip}:{port};transport=tls>", "bound", "<sip:{ip}:{port};transport=tls>"),
        ("Contact without a port", "<sip:%s@{ip};transport=tls>" % user, "bound", "<sip:%s@{ip};transport=tls>" % user),
        ("two Contacts in one header, comma-separated", "<sip:%s@{ip}:{port};transport=tls>, <sip:%s@{ip}:1;transport=tls>" % (user, user), "400", ""),
        ("two Contacts in one header without angle brackets", "sip:%s@{ip}:{port},sip:%s@{ip}:1" % (user, user), "400", ""),
        ("two Contact header lines", plain + "\nContact: <sip:%s@{ip}:1;transport=tls>" % user, "400", ""),
        ("a comma inside a quoted display name", '"a, b" ' + plain, "bound", plain),
        ("an unclosed quote in the display name", '"a ' + plain, "400", ""),
        ("a sips URI", "<sips:%s@{ip}:{port}>" % user, "bound", plain),
        ("a tel URI", "<tel:+4930123>", "400", ""),
        ("a percent-escaped user", "<sip:%%41%s@{ip}:{port};transport=tls>" % user, "bound", "<sip:%%41%s@{ip}:{port};transport=tls>" % user),
        ("a user of 64 characters", "<sip:%s@{ip}:{port};transport=tls>" % ("u" * 64), "bound", "<sip:%s@{ip}:{port};transport=tls>" % ("u" * 64)),
        ("a user of 65 characters", "<sip:%s@{ip}:{port};transport=tls>" % ("u" * 65), "400", ""),
        ("a $ in the user", "<sip:a$b@{ip}:{port};transport=tls>", "400", ""),
        ("a bad escape in the user", "<sip:%%zz%s@{ip}:{port};transport=tls>" % user, "400", ""),
        ("a host name", "<sip:%s@phone.example:{port};transport=tls>" % user, "bound", "<sip:%s@phone.example:{port};transport=tls>" % user),
        ("a bracketed IPv6 host", "<sip:%s@[2001:db8::1]:{port};transport=tls>" % user, "bound", "<sip:%s@[2001:db8::1]:{port};transport=tls>" % user),
        ("an underscore in the host", "<sip:%s@ph_one.example:{port};transport=tls>" % user, "400", ""),
        ("a numeric host that is not an IPv4 address", "<sip:%s@1234:{port};transport=tls>" % user, "400", ""),
        ("a host of 254 characters", "<sip:%s@%s:{port};transport=tls>" % (user, long_host), "400", ""),
        ("port 0", "<sip:%s@{ip}:0;transport=tls>" % user, "bound", "<sip:%s@{ip};transport=tls>" % user),
        ("a non-numeric expires parameter", plain + ";expires=abc", "400", ""),
        ("an expires parameter of 11 digits", plain + ";expires=12345678901", "400", ""),
    )
    for label, contact, expected, must in cases:
        time.sleep(0.15)
        conn = Tls(host)
        head = line_register(conn, host, user, ha1, contact.format(ip=conn.ip, port=conn.port))
        status = head.split("\r\n")[0] or "no reply"
        if expected == "bound":
            mine = [entry for entry in bindings(head) if own_binding(conn) in entry]
            ok = (status.startswith("SIP/2.0 200") and len(mine) == 1
                  and mine[0].startswith(must.format(ip=conn.ip, port=conn.port)))
            status = "%s, bound %s" % (status, [entry.replace(user, "<line>") for entry in mine])
        else:
            ok = status.startswith("SIP/2.0 " + expected)
        results.append((label, status, ok))
        conn.sock.close()
    conn = Tls(host)
    contact = "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)
    first = line_register(conn, host, user, ha1, contact)
    gone = line_register(conn, host, user, ha1, contact + ";expires=0")
    ok = (first.startswith("SIP/2.0 200") and any(own_binding(conn) in entry for entry in bindings(first))
          and gone.startswith("SIP/2.0 200") and not any(own_binding(conn) in entry for entry in bindings(gone)))
    results.append(("REGISTER, then the same Contact with expires=0 removes this connection's binding",
                    "%s, then %s" % (first.split("\r\n")[0], gone.split("\r\n")[0]), ok))
    conn.sock.close()
    return results

def malformed(host):
    conn = Tls(host)
    conn.send(options_text(host, "TLS", conn.ip, conn.port).replace("CSeq: 1 OPTIONS", "CSeq: 1 INVITE"))
    sanity = conn.final().split("\r\n")[0]
    conn.send("CANCEL sip:9198@%s SIP/2.0\nVia: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\nMax-Forwards: 70\n"
              "From: <sip:probe@%s>;tag=%s\nTo: <sip:9198@%s>\nCall-ID: %s\nCSeq: 1 CANCEL\nContent-Length: 0\n\n"
              % (host, conn.ip, conn.port, rid(), host, rid(), host, rid()))
    cancel = conn.final().split("\r\n")[0]
    return sanity, cancel

def contact_limit(host, csv):
    user, ha1 = line_ha1(csv, host)
    conns, statuses = [], []
    head = ""
    for number in range(3):
        if number:
            time.sleep(1.2)
        conn = Tls(host)
        conns.append(conn)
        head = line_register(conn, host, user, ha1, "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port))
        statuses.append(head.split("\r\n")[0])
    bound = bindings(head)
    held = [number + 1 for number, conn in enumerate(conns) if any(own_binding(conn) in entry for entry in bound)]
    print("REGISTER from three connections: %s; the third reply binds %d contacts, from connections %s"
          % (statuses, len(bound), held))
    for conn in conns:
        conn.sock.close()
    return all(status.startswith("SIP/2.0 200") for status in statuses) and len(bound) == 2 and held == [2, 3]

def register_and_drop(host, csv):
    user, ha1 = line_ha1(csv, host)
    conn = Tls(host)
    status = line_register(conn, host, user, ha1, "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)).split("\r\n")[0]
    conn.sock.close()
    print("REGISTER, then the TLS connection closed: %s" % status)
    return status.startswith("SIP/2.0 200")

def register_and_hold(host, csv, seconds):
    user, ha1 = line_ha1(csv, host)
    conn = Tls(host)
    status = line_register(conn, host, user, ha1, "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)).split("\r\n")[0]
    print("REGISTER, holding the TLS connection: %s" % status, flush=True)
    if not status.startswith("SIP/2.0 200"):
        conn.sock.close()
        return False
    print("ready", flush=True)
    try:
        time.sleep(seconds)
    except KeyboardInterrupt:
        pass
    conn.sock.close()
    return True

def pbx_over_tls(host, csv, account):
    user, ha1 = line_ha1(csv, host)
    conn = Tls(host)
    register = line_register(conn, host, user, ha1, "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)).split("\r\n")[0]
    conn.send("INVITE sip:%s@%s SIP/2.0\nVia: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\nMax-Forwards: 70\n"
              "From: <sip:pbx@%s>;tag=%s\nTo: <sip:%s@%s>\nCall-ID: %s\nCSeq: 1 INVITE\n"
              "Contact: <sip:pbx@%s:%d;transport=tls>\nContent-Length: 0\n\n"
              % (account, host, conn.ip, conn.port, rid(), host, rid(), account, host, rid(), conn.ip, conn.port))
    invite = conn.final().split("\r\n")[0]
    conn.sock.close()
    return register, invite

def options(host, transport):
    if transport == "tls":
        conn = Tls(host)
        conn.send(options_text(host, "TLS", conn.ip, conn.port))
        answer = conn.final(5).split("\r\n")[0]
        conn.sock.close()
        return answer or "no reply"
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.settimeout(3)
    sock.connect((socket.gethostbyname(host), 5060))
    own, port = sock.getsockname()[:2]
    sock.send(options_text(host, "UDP", own, port).replace("\n", "\r\n").encode())
    try:
        return sock.recv(65535).split(b"\r\n")[0].decode(errors="replace")
    except socket.timeout:
        return "no reply"

def pike(host, count):
    conn = Tls(host)
    conn.send("".join(options_text(host, "TLS", conn.ip, conn.port) for _ in range(count)))
    answered = 0
    while conn.message(3):
        answered += 1
    conn.sock.close()
    return answered

def digest_attempts(conn, host, user, ha1, count, timeout, aor=None):
    call = rid()
    ruri = "sip:%s" % host
    aor = aor or user

    def build(cseq, extra):
        return ("REGISTER %s SIP/2.0\nVia: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\nMax-Forwards: 70\n"
                "From: <sip:%s@%s>;tag=%s\nTo: <sip:%s@%s>\nCall-ID: %s\nCSeq: %d REGISTER\n"
                "Contact: <sip:%s@%s:%d;transport=tls>\n%sContent-Length: 0\n\n"
                % (ruri, conn.ip, conn.port, rid(), aor, host, call[:8], aor, host, call, cseq,
                   user, conn.ip, conn.port, extra))

    conn.send(build(1, ""))
    head = conn.final()
    statuses = []
    nonce = None
    for number in range(count):
        found = re.search(r'nonce="([^"]+)"', header(head, "WWW-Authenticate")) if head.startswith("SIP/2.0 401") else None
        if found:
            nonce = found.group(1)
        if nonce is None:
            statuses.append("no challenge: %s" % (head.split("\r\n")[0] or "no reply"))
            break
        ha2 = md5(("REGISTER:%s" % ruri).encode())
        answer = md5((ha1 + ":%s:00000001:probe:auth:%s" % (nonce, ha2)).encode())
        time.sleep(0.15)
        conn.send(build(number + 2, 'Authorization: Digest username="%s", realm="%s", nonce="%s", uri="%s", response="%s", '
                                    'algorithm=MD5, cnonce="probe", qop=auth, nc=00000001\n'
                                    % (user, host, nonce, ruri, answer)))
        head = conn.final(timeout)
        statuses.append(head.split("\r\n")[0] or "no reply")
    return statuses

def digest_block(host, csv, count, block, others):
    conn = Tls(host)
    ok = True
    for other in others:
        user, ha1 = line_ha1(other, host)
        statuses = digest_attempts(conn, host, user, ha1, count, 5)
        answered = sum(1 for status in statuses if status.startswith("SIP/2.0 401"))
        print("%d REGISTERs of the revoked or unknown user in %s with its own digest: %d answered 401" % (count, other, answered))
        ok = ok and answered == count
    time.sleep(0.15)
    conn.send(options_text(host, "TLS", conn.ip, conn.port))
    between = conn.final(3).split("\r\n")[0] or "no reply"
    print("OPTIONS from the same source after them: %s" % between)
    ok = ok and between.startswith("SIP/2.0 200")
    user, password = line_credentials(csv)
    wrong = md5(("%s:%s:%s" % (user, host, "not-" + password)).encode())
    statuses = digest_attempts(conn, host, user, wrong, count, 2)
    ok = expect_block(conn, host, statuses, count, block, "of a valid line with a wrong password") and ok
    conn.sock.close()
    return ok

def expect_block(conn, host, statuses, count, block, what):
    challenged = statuses[:block]
    dropped = statuses[block:]
    print("%d REGISTERs %s: the first %d answered %s, the rest %s"
          % (count, what, block, sorted(set(challenged)), sorted(set(dropped))))
    ok = (len(statuses) == count and all(status.startswith("SIP/2.0 401") for status in challenged)
          and all(status == "no reply" for status in dropped))
    time.sleep(0.15)
    conn.send(options_text(host, "TLS", conn.ip, conn.port))
    after = conn.final(3).split("\r\n")[0] or "no reply"
    print("OPTIONS from the same source afterwards: %s" % after)
    return ok and after == "no reply"

def mismatch_block(host, aor_csv, digest_csv, count, block):
    conn = Tls(host)
    conn.send(options_text(host, "TLS", conn.ip, conn.port))
    before = conn.final(3).split("\r\n")[0] or "no reply"
    print("OPTIONS from this source first: %s" % before)
    aor = line_credentials(aor_csv)[0]
    user, ha1 = line_ha1(digest_csv, host)
    statuses = digest_attempts(conn, host, user, ha1, count, 2, aor)
    ok = expect_block(conn, host, statuses, count, block, "under %s's AOR with %s's valid digest" % (csv_name(aor_csv), csv_name(digest_csv)))
    conn.sock.close()
    return before.startswith("SIP/2.0 200") and ok

def per_source_cap(host, cap):
    ctx = ssl.create_default_context()
    ctx.check_hostname = False
    ctx.verify_mode = ssl.CERT_NONE
    held, refused = [], []
    for number in range(1, cap + 2):
        try:
            raw = socket.create_connection((host, 5061), 10)
        except OSError as error:
            refused.append("%d (%s)" % (number, type(error).__name__))
            continue
        try:
            held.append(ctx.wrap_socket(raw, server_hostname=host))
        except OSError as error:
            refused.append("%d (%s)" % (number, type(error).__name__))
            raw.close()
    print("opened %d, refused %s" % (len(held), refused), flush=True)
    print("ready", flush=True)
    try:
        while True:
            time.sleep(1)
    except KeyboardInterrupt:
        for sock in held:
            sock.close()
        print("done", flush=True)

def tcp_options(target):
    sock = socket.create_connection((target, 5060), 10)
    sock.settimeout(10)
    own, port = sock.getsockname()[:2]
    sock.sendall(("OPTIONS sip:%s SIP/2.0\r\nVia: SIP/2.0/TCP %s:%d;branch=z9hG4bK%s;rport\r\nMax-Forwards: 70\r\n"
                  "From: <sip:pbx@%s>;tag=%s\r\nTo: <sip:%s>\r\nCall-ID: %s\r\nCSeq: 1 OPTIONS\r\nContent-Length: 0\r\n\r\n"
                  % (target, own, port, rid(), own, rid(), target, rid())).encode())
    try:
        return sock.recv(65535).split(b"\r\n")[0].decode(errors="replace")
    except socket.timeout:
        return "no reply"

def forged(host, pbx):
    results = []
    for method in ("MESSAGE", "BYE"):
        conn = Tls(host)
        body = "probe" if method == "MESSAGE" else ""
        kind = "Content-Type: text/plain\n" if body else ""
        conn.send("%s sip:probe@%s:5060 SIP/2.0\nVia: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\n"
                  "Route: <sip:%s;lr>\nMax-Forwards: 70\nFrom: <sip:a@example.com>;tag=f%s\n"
                  "To: <sip:b@example.com>;tag=t%s\nCall-ID: %s\nCSeq: 2 %s\n%sContent-Length: %d\n\n%s"
                  % (method, pbx, conn.ip, conn.port, rid(), host, rid(), rid(), rid(), method, kind, len(body), body))
        results.append("%s %s" % (method, conn.final().split("\r\n")[0]))
    return results

def stray_replies(target, via_host):
    address = socket.gethostbyname(target)
    listener = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    listener.connect((address, 5060))
    own = listener.getsockname()[0]
    listener = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    listener.bind((own, 0))
    listener.settimeout(0.5)
    port = listener.getsockname()[1]

    def reply(code, transport, edge_port):
        return ("SIP/2.0 %s\r\nVia: SIP/2.0/%s %s:%d;branch=z9hG4bK%s\r\nVia: SIP/2.0/UDP %s:%d;branch=z9hG4bK%s\r\n"
                "From: <sip:a@example.com>;tag=f%s\r\nTo: <sip:b@example.com>;tag=t%s\r\nCall-ID: %s\r\n"
                "CSeq: 1 INVITE\r\nContent-Length: 0\r\n\r\n"
                % (code, transport, via_host, edge_port, rid(), own, port, rid(), rid(), rid(), rid()))

    codes = ("200 OK", "180 Ringing", "486 Busy Here")
    sender = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    for code in codes:
        sender.sendto(reply(code, "UDP", 5060).encode(), (address, 5060))
    conn = Tls(target)
    for code in codes:
        conn.sock.sendall(reply(code, "TLS", 5061).encode())
    relayed = []
    deadline = time.time() + 3
    while time.time() < deadline:
        try:
            relayed.append(listener.recv(65535).split(b"\r\n")[0].decode(errors="replace"))
        except socket.timeout:
            pass
    listener.sendto(("OPTIONS sip:%s SIP/2.0\r\nVia: SIP/2.0/UDP %s:%d;branch=z9hG4bK%s;rport\r\nMax-Forwards: 70\r\n"
                     "From: <sip:probe@example.com>;tag=%s\r\nTo: <sip:%s>\r\nCall-ID: %s\r\nCSeq: 1 OPTIONS\r\n"
                     "Content-Length: 0\r\n\r\n" % (via_host, own, port, rid(), rid(), via_host, rid())).encode(), (address, 5060))
    try:
        control = listener.recv(65535).split(b"\r\n")[0].decode(errors="replace")
    except socket.timeout:
        control = "no reply"
    return relayed, control

def udp_http(host):
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.settimeout(3)
    target = (socket.gethostbyname(host), 5060)
    sock.sendto(b"POST /RPC HTTP/1.1\r\nHost: edge\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}", target)
    try:
        http = sock.recv(65535).split(b"\r\n")[0].decode(errors="replace")
    except socket.timeout:
        http = "no reply"
    port = sock.getsockname()[1]
    sock.sendto(("OPTIONS sip:%s SIP/2.0\r\nVia: SIP/2.0/UDP 0.0.0.0:%d;branch=z9hG4bK%s;rport\r\nMax-Forwards: 70\r\n"
                 "From: <sip:probe@example.com>;tag=%s\r\nTo: <sip:%s>\r\nCall-ID: %s\r\nCSeq: 1 OPTIONS\r\n"
                 "Content-Length: 0\r\n\r\n" % (host, port, rid(), rid(), host, rid())).encode(), target)
    try:
        sip = sock.recv(65535).split(b"\r\n")[0].decode(errors="replace")
    except socket.timeout:
        sip = "no reply"
    return http, sip

def case_sensitive(host, csv):
    user, ha1 = line_ha1(csv, host)
    results = []
    for what, name in (("the line itself", user), ("the upper-cased line user with the line's own HA1", user.upper())):
        conn = Tls(host)
        contact = "<sip:%s@%s:%d;transport=tls>" % (name, conn.ip, conn.port)
        status = line_register(conn, host, name, ha1, contact).split("\r\n")[0] or "no reply"
        conn.sock.close()
        print("REGISTER of %s: %s" % (what, status))
        results.append(status)
    return results[0].startswith("SIP/2.0 200") and results[1].startswith("SIP/2.0 401")

line_headers = ("P-Asserted-Identity: <sip:+4930123@evil.example>\nP-Preferred-Identity: <sip:+4930123@evil.example>\n"
                "Remote-Party-ID: <sip:+4930123@evil.example>;party=calling;screen=yes;privacy=off\n"
                "Diversion: <sip:+4930123@evil.example>;reason=unconditional\nHistory-Info: <sip:+4930123@evil.example>;index=1\n"
                "Referred-By: <sip:+4930123@evil.example>\nP-Called-Party-ID: <sip:+4930123@evil.example>\n"
                "Identity: evil.example;info=<https://evil.example/cert>;alg=ES256;ppt=shaken\n"
                "P-Charging-Vector: icid-value=evil.example\nReplaces: call@evil.example;to-tag=1;from-tag=2\n"
                "Join: call@evil.example;to-tag=1;from-tag=2\nTarget-Dialog: call@evil.example;local-tag=1;remote-tag=2\n"
                "Route: <sip:evil.example;lr>\nRecord-Route: <sip:evil.example;lr>\n")

def call_out(host, csv, callee, mode, expected):
    user, ha1 = line_ha1(csv, host)
    conn = Tls(host)
    contact = "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)
    if mode == "dirty":
        head, call, _ = line_invite(conn, host, user, ha1, callee, contact, headers=line_headers,
                                    sender='"Boss evil.example" <sip:%s@evil.example>' % user)
    elif mode == "foreign-user":
        head, call, _ = line_invite(conn, host, user, ha1, callee, contact, sender="<sip:boss@%s>" % host)
    else:
        head, call, _ = line_invite(conn, host, user, ha1, callee, contact)
    conn.sock.close()
    status = head.split("\r\n")[0] or "no reply"
    print("call-id %s" % call)
    print("%s INVITE of %s to %s: %s" % (mode, csv_name(csv), callee, status))
    return status.startswith("SIP/2.0 " + expected)

def ring(lines, timeout):
    for name, conn, user, ha1, contact, tos in lines:
        head = conn.message(timeout)
        if head.startswith("INVITE "):
            found = re.search(r"sip:([^@>;]+)@", header(head, "To"))
            tos.append(found.group(1) if found else "?")
            conn.send("SIP/2.0 486 Busy Here\n%s\nFrom: %s\nTo: %s;tag=%s\nCall-ID: %s\nCSeq: %s\nContent-Length: 0\n\n" % (
                "\n".join(line.strip() for line in re.findall(r"(?im)^via:.*$", head)), header(head, "From"),
                header(head, "To"), rid(), header(head, "Call-ID"), header(head, "CSeq")))

def watch(host, seconds, callee, csvs):
    lines = []
    for number, csv in enumerate(csvs):
        if number:
            time.sleep(0.3)
        user, ha1 = line_ha1(csv, host)
        conn = Tls(host)
        contact = "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)
        status = line_register(conn, host, user, ha1, contact).split("\r\n")[0] or "no reply"
        print("%s REGISTER: %s" % (csv_name(csv), status), flush=True)
        if not status.startswith("SIP/2.0 200"):
            return False
        lines.append((csv_name(csv), conn, user, ha1, contact, []))
    print("ready", flush=True)
    deadline = time.time() + seconds
    try:
        while time.time() < deadline:
            ring(lines, 0.05)
    except KeyboardInterrupt:
        pass
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    end = time.time() + 1
    while time.time() < end:
        ring(lines, 0.05)
    for name, conn, user, ha1, contact, tos in lines:
        print("%s got %d INVITE, to %s" % (name, len(tos), ",".join(tos) or "-"), flush=True)
        if callee != "-":
            head = line_invite(conn, host, user, ha1, callee, contact)[0]
            print("%s outbound: %s" % (name, head.split("\r\n")[0] or "no reply"), flush=True)
        conn.sock.close()
    return True

def plain_device(host):
    results = []
    for transport in ("udp", "tcp"):
        for method, ruri, to in (("REGISTER", "sip:%s" % host, "sip:probe@%s" % host),
                                 ("INVITE", "sip:9198@%s" % host, "sip:9198@%s" % host),
                                 ("OPTIONS", "sip:%s" % host, "sip:%s" % host),
                                 ("CANCEL", "sip:9198@%s" % host, "sip:9198@%s" % host)):
            def build(kind, ip, port):
                return ("%s %s SIP/2.0\nVia: SIP/2.0/%s %s:%d;branch=z9hG4bK%s;rport\nMax-Forwards: 70\n"
                        "From: <sip:probe@%s>;tag=%s\nTo: <%s>\nCall-ID: %s\nCSeq: 1 %s\n"
                        "Contact: <sip:probe@%s:%d;transport=%s>\nContent-Length: 0\n\n"
                        % (method, ruri, kind, ip, port, rid(), host, rid(), to, rid(), method, ip, port, kind.lower()))
            results.append(("%s over %s" % (method, transport), plain_final(host, transport, build)))
    return results

def wait_signal(signalled, count, seconds):
    deadline = time.time() + seconds
    while len(signalled) < count and time.time() < deadline:
        time.sleep(0.1)

def plain_in_dialog(host, csv, callee, seconds):
    signalled = []
    signal.signal(signal.SIGUSR1, lambda number, frame: signalled.append(number))
    user, ha1 = line_ha1(csv, host)
    conn = Tls(host)
    contact = "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)
    head, call, tag = line_invite(conn, host, user, ha1, callee, contact, sdp(conn.ip))
    print("call-id %s" % call, flush=True)
    if not head.startswith("SIP/2.0 200"):
        print("INVITE: %s" % (head.split("\r\n")[0] or "no reply"), flush=True)
        return False
    dialog = answered(head)
    conn.send(in_call("ACK", "TLS", conn.ip, conn.port, dialog, user, host, tag, call, 2))
    print("call up", flush=True)
    wait_signal(signalled, 1, seconds)
    results = []
    cseq = 2
    for method in ("INVITE", "BYE"):
        for transport in ("udp", "tcp"):
            cseq += 1
            extra = "Contact: <sip:%s@%s:%d;transport=%s>\n" % (user, conn.ip, conn.port, transport) if method == "INVITE" else ""

            def build(kind, ip, port):
                return in_call(method, kind, ip, port, dialog, user, host, tag, call, cseq, extra)
            results.append(("in-dialog %s over %s" % (method, transport), plain_final(host, transport, build), "403"))
    print("forged done", flush=True)
    wait_signal(signalled, 2, seconds)
    conn.send(in_call("BYE", "TLS", conn.ip, conn.port, dialog, user, host, tag, call, cseq + 1))
    results.append(("the line's BYE over tls", conn.final().split("\r\n")[0] or "no reply", "200"))
    conn.sock.close()
    for what, status, expected in results:
        print("%s: %s" % (what, status))
    return all(status.startswith("SIP/2.0 " + expected) for _, status, expected in results)

def cap_accounts(host, csv, other, callee, other_callee, most):
    user, ha1 = line_ha1(csv, host)
    conn = Tls(host)
    contact = "<sip:%s@%s:%d;transport=tls>" % (user, conn.ip, conn.port)
    up, status = [], "no call"
    for number in range(most):
        time.sleep(0.5)
        head, call, tag = line_invite(conn, host, user, ha1, callee, contact, sdp(conn.ip, 40000 + 2 * number))
        status = head.split("\r\n")[0] or "no reply"
        if not head.startswith("SIP/2.0 200"):
            break
        dialog = answered(head)
        conn.send(in_call("ACK", "TLS", conn.ip, conn.port, dialog, user, host, tag, call, 2))
        up.append((dialog, call, tag))
    print("%s: %d calls connected, then %s" % (csv_name(csv), len(up), status), flush=True)
    other_user, other_ha1 = line_ha1(other, host)
    side = Tls(host)
    side_contact = "<sip:%s@%s:%d;transport=tls>" % (other_user, side.ip, side.port)
    other_status = line_invite(side, host, other_user, other_ha1, other_callee, side_contact)[0].split("\r\n")[0] or "no reply"
    side.sock.close()
    print("meanwhile %s to %s: %s" % (csv_name(other), other_callee, other_status), flush=True)
    byes = []
    for dialog, call, tag in up:
        time.sleep(0.2)
        conn.send(in_call("BYE", "TLS", conn.ip, conn.port, dialog, user, host, tag, call, 3))
        byes.append(conn.final().split("\r\n")[0] or "no reply")
    conn.sock.close()
    print("BYEs of the connected calls: %s" % sorted(set(byes)))
    return (len(up) == most - 1 and status.startswith("SIP/2.0 486") and other_status.startswith("SIP/2.0 404")
            and all(bye.startswith("SIP/2.0 200") for bye in byes))

command = sys.argv[1]
if command == "digest-domain":
    host, line = sys.argv[2], sys.argv[3]
    ok = True
    for method in ("REGISTER", "INVITE"):
        for name, ha1 in (("empty", b""), ("32 NUL bytes", b"\x00" * 32)):
            status = digest_with_domain(host, line, method, ha1)
            print("%s, digest user <line>@%s, HA1 %s: %s" % (method, host, name, status))
            ok = ok and status.startswith("SIP/2.0 403")
        status = digest_with_domain(host, line, method, b"", pair=True)
        print("%s, digest user <line>@%s plus a second header with the bare line: %s" % (method, host, status))
        ok = ok and status.startswith("SIP/2.0 400")
    sys.exit(0 if ok else 1)
if command == "contact-rules":
    results = contact_rules(sys.argv[2], sys.argv[3])
    for label, method, status, ok in results:
        print("%s %s, %s: %s" % ("ok  " if ok else "BAD ", method, label, status))
    sys.exit(0 if all(ok for _, _, _, ok in results) else 1)
if command == "in-dialog":
    lines, ok = in_dialog(sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5], int(sys.argv[6]))
    print("\n".join(lines))
    sys.exit(0 if ok else 1)
if command == "listen":
    listen(sys.argv[2], int(sys.argv[3]))
    sys.exit(0)
if command == "raw-replies":
    sys.exit(0 if raw_replies(sys.argv[2], sys.argv[3], int(sys.argv[4])) else 1)
if command == "alias-bye":
    sys.exit(0 if alias_bye(sys.argv[2], sys.argv[3], int(sys.argv[4])) else 1)
if command == "db-frozen":
    sys.exit(0 if db_frozen(sys.argv[2], sys.argv[3], float(sys.argv[4])) else 1)
if command == "per-source-cap":
    per_source_cap(sys.argv[2], int(sys.argv[3]))
    sys.exit(0)
if command == "tcp-options":
    answer = tcp_options(sys.argv[2])
    print("OPTIONS over TCP from the PBX address: %s" % answer)
    sys.exit(0 if answer.startswith("SIP/2.0 200") else 1)
if command == "forged":
    results = forged(sys.argv[2], sys.argv[3])
    print("\n".join(results))
    sys.exit(0 if all(" SIP/2.0 481" in result for result in results) else 1)
if command == "stray-reply":
    relayed, control = stray_replies(sys.argv[2], sys.argv[3])
    print("stray replies relayed to the second Via: %s; OPTIONS from the same socket: %s" % (relayed, control))
    sys.exit(0 if not relayed and control.startswith("SIP/2.0 ") else 1)
if command == "udp-http":
    http, sip = udp_http(sys.argv[2])
    print("HTTP over UDP: %s; SIP OPTIONS over UDP from the same socket: %s" % (http, sip))
    sys.exit(0 if http == "no reply" and sip.startswith("SIP/2.0 403") else 1)
if command == "contact-shapes":
    results = contact_shapes(sys.argv[2], sys.argv[3])
    for label, status, ok in results:
        print("%s %s: %s" % ("ok  " if ok else "BAD ", label, status))
    sys.exit(0 if all(ok for _, _, ok in results) else 1)
if command == "malformed":
    sanity, cancel = malformed(sys.argv[2])
    print("OPTIONS whose CSeq names INVITE: %s; CANCEL that matches no transaction: %s" % (sanity, cancel))
    sys.exit(0 if sanity.startswith("SIP/2.0 400") and cancel.startswith("SIP/2.0 481") else 1)
if command == "contact-limit":
    sys.exit(0 if contact_limit(sys.argv[2], sys.argv[3]) else 1)
if command == "register-drop":
    sys.exit(0 if register_and_drop(sys.argv[2], sys.argv[3]) else 1)
if command == "register-hold":
    sys.exit(0 if register_and_hold(sys.argv[2], sys.argv[3], float(sys.argv[4])) else 1)
if command == "pbx-over-tls":
    register, invite = pbx_over_tls(sys.argv[2], sys.argv[3], sys.argv[4])
    print("from the PBX address over TLS: REGISTER with a line digest %s; INVITE to the account without credentials %s"
          % (register, invite))
    sys.exit(0 if register.startswith("SIP/2.0 200") and invite.startswith("SIP/2.0 407") else 1)
if command == "options":
    answer = options(sys.argv[2], sys.argv[3])
    print("%s OPTIONS over %s: %s" % (utc(), sys.argv[3], answer))
    sys.exit(0 if answer.startswith("SIP/2.0 " + sys.argv[4]) else 1)
if command == "pike":
    count = int(sys.argv[3])
    answered = pike(sys.argv[2], count)
    print("%d OPTIONS in one burst over one TLS connection, %d answered" % (count, answered))
    sys.exit(0 if 0 < answered < count else 1)
if command == "digest-block":
    sys.exit(0 if digest_block(sys.argv[2], sys.argv[3], int(sys.argv[4]), int(sys.argv[5]), sys.argv[6:]) else 1)
if command == "digest-mismatch":
    sys.exit(0 if mismatch_block(sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5]), int(sys.argv[6])) else 1)
if command == "case-sensitive":
    sys.exit(0 if case_sensitive(sys.argv[2], sys.argv[3]) else 1)
if command == "call-out":
    sys.exit(0 if call_out(sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5], sys.argv[6]) else 1)
if command == "watch":
    sys.exit(0 if watch(sys.argv[2], float(sys.argv[3]), sys.argv[4], sys.argv[5:]) else 1)
if command == "knock":
    knock(sys.argv[2], int(sys.argv[3]))
    sys.exit(0)
if command == "plain-device":
    results = plain_device(sys.argv[2])
    for what, status in results:
        print("%s from a non-PBX source: %s" % (what, status))
    sys.exit(0 if all(status.startswith("SIP/2.0 403") for _, status in results) else 1)
if command == "plain-in-dialog":
    sys.exit(0 if plain_in_dialog(sys.argv[2], sys.argv[3], sys.argv[4], float(sys.argv[5])) else 1)
if command == "cap-accounts":
    sys.exit(0 if cap_accounts(sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5], sys.argv[6], int(sys.argv[7])) else 1)
sys.exit(2)
PROBE

usage() {
    cat <<'USAGE'
usage: edge-tests.sh [down]

  (none)  start Postgres, a PBX (Asterisk) and the edge in the interop lab, run the edge
          scenarios with SIPp and probes, print PASS or FAIL per check and remove everything
          again; exits 1 at the first failure, or after the last step with EDGE_KEEP_GOING=1
  down    remove what a run left behind

EDGE_WAIT_SECONDS is the start-up wait (default 420), EDGE_STEP_SECONDS the wait of one
step (default 30). EDGE_KEEP_GOING=1 runs every step and lists the failed ones at the end.
Logs of a failed run go to interop/.generated/edge-report (EDGE_REPORT_DIR).
USAGE
}

compose() {
    podman compose -f "$interop/compose.yaml" --profile edge "$@"
}

container_state() {
    podman inspect --format '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}-{{end}}' "$1" 2>/dev/null || echo "missing -"
}

container_ip() {
    podman inspect --format '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$1"
}

wait_healthy() {
    local name state deadline=$((SECONDS + wait_seconds))
    for name in "$@"; do
        while :; do
            state="$(container_state "$name")"
            case "$state" in
                "running healthy") break ;;
                "exited "* | "stopped "* | "missing "*)
                    echo "$name is not running ($state)" >&2
                    return 1
                    ;;
            esac
            if [ "$SECONDS" -ge "$deadline" ]; then
                echo "timed out after ${wait_seconds}s waiting for $name" >&2
                return 1
            fi
            sleep 2
        done
    done
}

ha1() {
    printf '%s:%s:%s' "$1" "$2" "$3" | md5sum | cut -d ' ' -f 1
}

line_user() {
    cat "$secrets_dir/user-$1"
}

line_password() {
    cat "$secrets_dir/value-line-$1"
}

mask_secrets() {
    local file
    if [ "${GITHUB_ACTIONS:-}" != "true" ]; then
        return 0
    fi
    for file in "$secrets_dir"/value-*; do
        printf '::add-mask::%s\n' "$(tr -d '\r\n' <"$file")"
    done
}

write_csv() {
    printf 'SEQUENTIAL\n%s;%s;%s\n' "$2" "$3" "$4" >"$sipp_secrets/$1.csv"
}

make_secrets() {
    local name
    rm -rf "$secrets_dir"
    mkdir -p "$state_dir"
    (
        umask 077
        mkdir "$secrets_dir" "$sipp_secrets"
        openssl rand -hex 24 >"$secrets_dir/value-postgres"
        openssl rand -hex 24 >"$secrets_dir/value-edge-db"
        openssl rand -hex 32 >"$secrets_dir/value-rpc-token"
        for name in "${lines[@]}" y "${group_lines[@]}" wrong unknown; do
            openssl rand -hex 16 >"$secrets_dir/value-line-$name"
            printf 'l%s\n' "$(openssl rand -hex 8)" >"$secrets_dir/user-$name"
        done
        tr -d '\n' <"$secrets_dir/value-postgres" >"$secrets_dir/postgres_password"
        printf 'edge-db.lab:5432:hail:hail_edge:%s\n' "$(cat "$secrets_dir/value-edge-db")" >"$secrets_dir/pgpass"
        printf "alter role hail_edge password '%s';\n" "$(cat "$secrets_dir/value-edge-db")" >"$secrets_dir/role.sql"
        for name in "${lines[@]}" y "${group_lines[@]}" unknown; do
            write_csv "line-$name" "$(line_user "$name")" "$(line_password "$name")" "$(line_user "$name")"
            ha1 "$(line_user "$name")" "$edge_domain" "$(line_password "$name")" >"$secrets_dir/value-ha1-$name"
        done
        write_csv line-wrong "$(line_user a)" "$(line_password wrong)" "$(line_user a)"
        write_csv line-mismatch "$(line_user b)" "$(line_password a)" "$(line_user a)"
    )
    write_seed
    mask_secrets
}

device_user() {
    if [ "$1" = e ]; then
        printf '%s' "$group_user_id"
    else
        printf '%s' "$user_id"
    fi
}

write_seed() {
    local name
    (
        umask 077
        {
            printf 'begin;\n'
            printf "insert into organisation (id, name, slug) values ('%s', 'Edge lab', 'edge-lab');\n" "$org_id"
            printf "insert into app_user (id, org_id, email) values ('%s', '%s', 'edge-lab@example.com');\n" "$user_id" "$org_id"
            printf "insert into app_user (id, org_id, email) values ('%s', '%s', 'edge-lab-group@example.com');\n" "$group_user_id" "$org_id"
            printf "insert into app_group (id, org_id, name) values ('%s', '%s', 'Edge lab');\n" "$group_id" "$org_id"
            printf "insert into group_member (org_id, group_id, user_id) values ('%s', '%s', '%s');\n" "$org_id" "$group_id" "$group_user_id"
            printf "insert into sip_server (id, org_id, domain, port, default_credential_mode) values ('%s', '%s', '%s', 5060, 'edge');\n" "$server_id" "$org_id" "$account_domain"
            printf "insert into sip_account (id, org_id, sip_server_id, aor, auth_user, credential_mode) values ('%s', '%s', '%s', 'sip:%s@%s', '%s', 'edge');\n" \
                "$account_id" "$org_id" "$server_id" "$pbx_user" "$account_domain" "$pbx_user"
            printf "insert into assignment (id, org_id, account_id, user_id) values ('%s', '%s', '%s', '%s');\n" "$user_assignment_id" "$org_id" "$account_id" "$user_id"
            printf "insert into assignment (id, org_id, account_id, group_id) values ('%s', '%s', '%s', '%s');\n" "$group_assignment_id" "$org_id" "$account_id" "$group_id"
            for name in "${lines[@]}"; do
                printf "insert into device (id, org_id, user_id, client_id, platform, app_version, core_version) values ('0e1d0000-0000-4000-8000-0000000000%s1', '%s', '%s', 'hail-ios', 'ios', '0.0.0', '0.0.0');\n" \
                    "$name" "$org_id" "$(device_user "$name")"
                printf "insert into edge.edge_line (id, org_id, account_id, device_id, line_user, domain, secret_ref, ha1) values ('0e1d0000-0000-4000-8000-0000000000%s2', '%s', '%s', '0e1d0000-0000-4000-8000-0000000000%s1', '%s', '%s', '0e1d0000-0000-4000-8000-0000000000%s3', '%s');\n" \
                    "$name" "$org_id" "$account_id" "$name" "$(line_user "$name")" "$edge_domain" "$name" "$(cat "$secrets_dir/value-ha1-$name")"
            done
            printf "insert into sip_account (id, org_id, sip_server_id, aor, auth_user, credential_mode) values ('%s', '%s', '%s', 'sip:%s@%s', '%s', 'edge');\n" \
                "$account_y_id" "$org_id" "$server_id" "$pbx_user_y" "$account_domain" "$pbx_user_y"
            printf "insert into assignment (id, org_id, account_id, user_id) values ('%s', '%s', '%s', '%s');\n" "$y_assignment_id" "$org_id" "$account_y_id" "$user_id"
            printf "insert into device (id, org_id, user_id, client_id, platform, app_version, core_version) values ('%s', '%s', '%s', 'hail-ios', 'ios', '0.0.0', '0.0.0');\n" \
                "$y_device_id" "$org_id" "$user_id"
            printf "insert into edge.edge_line (id, org_id, account_id, device_id, line_user, domain, secret_ref, ha1) values ('0e1d0000-0000-4000-8000-000000000092', '%s', '%s', '%s', '%s', '%s', '0e1d0000-0000-4000-8000-000000000093', '%s');\n" \
                "$org_id" "$account_y_id" "$y_device_id" "$(line_user y)" "$edge_domain" "$(cat "$secrets_dir/value-ha1-y")"
            printf 'commit;\n'
        } >"$secrets_dir/seed.sql"
        {
            for name in "${group_lines[@]}"; do
                printf "insert into device (id, org_id, user_id, client_id, platform, app_version, core_version) values ('%s%s', '%s', '%s', 'hail-ios', 'ios', '0.0.0', '0.0.0');\n" \
                    "$group_device_prefix" "${name#g}" "$org_id" "$group_user_id"
                printf "insert into edge.edge_line (id, org_id, account_id, device_id, line_user, domain, secret_ref, ha1) values ('0e1d0000-0000-4000-8000-0000000072%s', '%s', '%s', '%s%s', '%s', '%s', '0e1d0000-0000-4000-8000-0000000073%s', '%s');\n" \
                    "${name#g}" "$org_id" "$account_id" "$group_device_prefix" "${name#g}" "$(line_user "$name")" "$edge_domain" "${name#g}" "$(cat "$secrets_dir/value-ha1-$name")"
            done
        } >"$secrets_dir/group-lines.sql"
    )
}

db() {
    podman exec -i "$edge_db" psql -X -q -v ON_ERROR_STOP=1 --username hail --dbname hail "$@"
}

edge_cert() {
    local dir="$generated/edge"
    if [ -f "$dir/cert.pem" ] && [ -f "$dir/key.pem" ] \
        && openssl verify -CAfile "$generated/ca.pem" "$dir/cert.pem" >/dev/null 2>&1 \
        && openssl x509 -in "$dir/cert.pem" -noout -checkend 86400 >/dev/null; then
        return 0
    fi
    rm -rf "$dir"
    mkdir -p "$dir"
    (
        umask 077
        openssl genrsa -out "$dir/key.pem" 2048 2>/dev/null
        openssl req -new -key "$dir/key.pem" -subj "/O=Hail interop lab/CN=$edge_domain" -out "$dir/req.csr"
        printf 'subjectAltName=DNS:%s,DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth,clientAuth\n' "$edge_domain" >"$dir/ext.cnf"
        openssl x509 -req -in "$dir/req.csr" -CA "$generated/ca.pem" -CAkey "$generated/ca.key" \
            -CAserial "$dir/ca.srl" -CAcreateserial -sha256 -days 30 -extfile "$dir/ext.cnf" -out "$dir/cert.pem" 2>/dev/null
        rm -f "$dir/req.csr" "$dir/ext.cnf" "$dir/ca.srl"
    )
    chmod 600 "$dir/key.pem"
    chmod 644 "$dir/cert.pem"
}

cmd_up() {
    local file
    cmd_down >/dev/null 2>&1 || true
    if ! podman network exists "$network"; then
        remember edge-network
    fi
    "$interop/certs/gen.sh"
    edge_cert
    rm -rf "$report_dir"
    mkdir -p "$report_dir/sipp"
    make_secrets
    if ! podman image exists "$sipp_image"; then
        podman compose -f "$interop/compose.yaml" --profile tools build sipp >"$report_dir/build-sipp.log" 2>&1
    fi
    podman build --platform linux/amd64 --file "$repo/edge/Containerfile" --tag "$edge_image" "$repo" \
        >"$report_dir/build-edge.log" 2>&1
    compose up -d edge-db edge-pbx
    wait_healthy "$edge_db" "$edge_pbx"
    for file in "$repo"/crates/hail-server/migrations/*.sql; do
        db --single-transaction <"$file" >/dev/null
    done
    db <"$repo/deploy/edge-role.sql" >/dev/null
    db <"$secrets_dir/role.sql" >/dev/null
    db <"$secrets_dir/seed.sql" >/dev/null
    pbx_ip="$(container_ip "$edge_pbx")"
    db_ip="$(container_ip "$edge_db")"
    if [ -z "$pbx_ip" ] || [ -z "$db_ip" ]; then
        echo "cannot find the addresses of $edge_pbx and $edge_db" >&2
        return 1
    fi
    export HAIL_EDGE_LAB_PBX_SOURCES="$db_ip/32, $pbx_ip/32"
    compose up -d --no-deps --no-build edge
    wait_healthy "$edge"
    edge_ip="$(container_ip "$edge")"
    echo "edge lab is up: PBX sources $HAIL_EDGE_LAB_PBX_SOURCES"
}

run_sipp() {
    local name="$1" limit="${sipp_limit:-$step_seconds}" calls="${sipp_calls:-1}"
    shift
    podman run --rm --name "hail-edge-sipp-$$-$name" --network "$network" --workdir /tmp \
        -v "$interop/sipp:/scenarios:ro" \
        -v "$generated/ca.pem:/certs/ca.pem:ro" \
        -v "$generated/sipp:/certs/client:ro" \
        -v "$sipp_secrets:/edge-secrets:ro" \
        --entrypoint sh "$sipp_image" /scenarios/run-scenario.sh "$@" \
        -m "$calls" -timeout "${limit}s" -nostdin >"$report_dir/sipp/$name.log" 2>&1
}

run_sipp_as_pbx() {
    local name="$1"
    shift
    podman run --rm --name "hail-edge-sipp-$$-$name" --network "container:$edge_pbx" --workdir /tmp \
        -v "$interop/sipp:/scenarios:ro" \
        --entrypoint sh "$sipp_image" /scenarios/run-scenario.sh "$edge_ip:5060" -t u1 -p 5099 "$@" \
        -m 1 -timeout "${step_seconds}s" -nostdin >"$report_dir/sipp/$name.log" 2>&1
}

run_probe() {
    local name="$1"
    shift
    podman run --rm -i --name "hail-edge-sipp-$$-$name" --network "$network" \
        -v "$sipp_secrets:/edge-secrets:ro" --entrypoint python3 \
        "$edge_image" - "$@" <<<"$probe_py" >"$report_dir/sipp/$name.log" 2>&1
}

run_probe_in() {
    local namespace="$1" name="$2"
    shift 2
    podman run --rm -i --name "hail-edge-sipp-$$-$name" --network "container:$namespace" \
        -v "$sipp_secrets:/edge-secrets:ro" --entrypoint python3 \
        "$edge_image" - "$@" <<<"$probe_py" >"$report_dir/sipp/$name.log" 2>&1
}

run_probe_as_pbx() {
    run_probe_in "$edge_pbx" "$@"
}

start_probe() {
    local name="$1" net="$2"
    shift 2
    podman run -d --name "hail-edge-sipp-$$-$name" --network "$net" \
        -v "$sipp_secrets:/edge-secrets:ro" --entrypoint python3 \
        "$edge_image" -u -c "$probe_py" "$@" >/dev/null
}

wait_ready() {
    local name="hail-edge-sipp-$$-$1" marker="${2:-ready}" deadline=$((SECONDS + step_seconds))
    until podman logs "$name" 2>/dev/null | grep -q -x -F "$marker"; do
        if [ "$SECONDS" -ge "$deadline" ]; then
            note "the probe $1 did not print '$marker' within ${step_seconds}s"
            return 1
        fi
        sleep 1
    done
}

start_line() {
    local name="$1" csv="$2" answer="$3" hold="${4:-12000}"
    podman run -d --name "hail-edge-sipp-$$-$name" --network "$network" --workdir /tmp \
        -v "$interop/sipp:/scenarios:ro" \
        -v "$generated/ca.pem:/certs/ca.pem:ro" \
        -v "$generated/sipp:/certs/client:ro" \
        -v "$sipp_secrets:/edge-secrets:ro" \
        --entrypoint sh "$sipp_image" /scenarios/run-scenario.sh "$edge_domain:5061" "${tls[@]}" \
        -sf /scenarios/edge-register.xml -oocsf "/scenarios/$answer" -inf "/edge-secrets/$csv.csv" \
        -key domain "$edge_domain" -d "$hold" -m 1 -timeout "$((hold / 1000 + step_seconds))s" -nostdin >/dev/null
}

wait_line() {
    local name="hail-edge-sipp-$$-$1" code deadline=$((SECONDS + step_seconds * 2 + 10))
    while [ "$(podman inspect --format '{{.State.Status}}' "$name" 2>/dev/null || echo missing)" = running ]; do
        if [ "$SECONDS" -ge "$deadline" ]; then
            podman rm -f -v --time 1 "$name" >/dev/null 2>&1 || true
            echo "the SIPp line $1 did not finish" >"$report_dir/sipp/$1.log"
            return 1
        fi
        sleep 1
    done
    podman logs "$name" >"$report_dir/sipp/$1.log" 2>&1 || true
    code="$(podman inspect --format '{{.State.ExitCode}}' "$name" 2>/dev/null || echo 1)"
    podman rm -f -v "$name" >/dev/null 2>&1 || true
    [ "$code" = "0" ]
}

stop_line() {
    podman rm -f -v --time 1 "hail-edge-sipp-$$-$1" >/dev/null 2>&1 || true
}

log_count() {
    podman logs "$1" 2>&1 | grep -c -E "$2" || true
}

edge_error_lines() {
    podman logs "$edge" 2>&1 | grep -E ' (ERROR|CRITICAL|ALERT|BUG): ' | grep -v -E ': tls \[' || true
}

edge_error_count() {
    edge_error_lines | grep -c . || true
}

note() {
    printf '%s\n' "$*" >>"$report_dir/steps.log"
}

wait_log() {
    local container="$1" pattern="$2" before="$3" deadline=$((SECONDS + step_seconds))
    while [ "$(log_count "$container" "$pattern")" -le "$before" ]; do
        if [ "$SECONDS" -ge "$deadline" ]; then
            note "no new log line matching '$pattern' in $container within ${step_seconds}s"
            return 1
        fi
        sleep 1
    done
}

registered_marker() {
    printf 'edge: line %s registration processed' "$(line_user "$1")"
}

pbx_contacts() {
    local user="${1:-$pbx_user}" output
    if ! output="$(podman exec "$edge_pbx" asterisk -rx 'pjsip show contacts' 2>&1)"; then
        note "asterisk -rx 'pjsip show contacts' failed: $output"
        return 1
    fi
    if ! printf '%s\n' "$output" | grep -q -E 'Objects found: [0-9]+|No objects found'; then
        note "asterisk -rx 'pjsip show contacts' printed no object count: $output"
        return 1
    fi
    printf '%s\n' "$output" | grep -E "^ *Contact: +$user/" || true
}

wait_contacts() {
    local want="$1" user="${2:-$pbx_user}" account="${3:-$account_id}" contacts count deadline=$((SECONDS + step_seconds))
    while :; do
        contacts="$(pbx_contacts "$user")" || return 1
        count="$(printf '%s' "$contacts" | grep -c . || true)"
        if [ "$count" = "$want" ] && { [ "$want" = 0 ] || printf '%s' "$contacts" | grep -q -F "/sip:$account@"; }; then
            return 0
        fi
        if [ "$SECONDS" -ge "$deadline" ]; then
            note "the PBX holds $count contacts for $user, expected $want:"
            note "$contacts"
            return 1
        fi
        sleep 1
    done
}

edge_http() {
    local port="$1" body="$2" auth="${3:-token}" target="${4:-POST /RPC}"
    podman exec -i "$edge" bash -c '
        case "$2" in
            token) credentials="Authorization: Bearer $(tr -d "\r\n" </run/secrets/rpc_token)\r\n" ;;
            wrong) credentials="Authorization: Bearer $(openssl rand -hex 32)\r\n" ;;
            basic) credentials="Authorization: Basic $(printf "edge:%s" "$(tr -d "\r\n" </run/secrets/rpc_token)" | base64 -w 0)\r\n" ;;
            none) credentials="" ;;
            *) exit 2 ;;
        esac
        exec 3<>"/dev/tcp/127.0.0.1/$1" || exit 1
        body="$(cat)"
        printf "%s HTTP/1.1\r\nHost: edge\r\n${credentials}Content-Type: application/json\r\nContent-Length: %s\r\n\r\n%s" "$3" "${#body}" "$body" >&3
        timeout 2 cat <&3 || true
    ' edge-http "$port" "$auth" "$target" <<<"$body"
}

edge_https() {
    podman exec -i "$edge" bash -c '
        body="$(cat)"
        printf "POST /RPC HTTP/1.1\r\nHost: edge\r\nContent-Type: application/json\r\nContent-Length: %s\r\n\r\n%s" "${#body}" "$body" \
            | timeout 3 openssl s_client -quiet -connect 127.0.0.1:5061 -servername edge.lab 2>/dev/null || true
    ' <<<"$1"
}

rpc_body() {
    printf '{"jsonrpc":"2.0","method":"%s","params":["%s"],"id":7}' "$1" "${2:-$account_id}"
}

rpc_call() {
    local response
    response="$(edge_http 5080 "$(rpc_body "$1" "${2:-$account_id}")")"
    note "RPC $1:" "$response"
    printf '%s' "$response" | head -n 1 | grep -q ' 200 ' || return 1
    printf '%s' "$response" | grep -q '"id":7' || return 1
    if printf '%s' "$response" | grep -q '"error"'; then
        return 1
    fi
    rpc_response="$response"
}

upstream_diff_expires() {
    rpc_call uac.reg_info >/dev/null || return 1
    printf '%s' "$rpc_response" | sed -n 's/.*"diff_expires":\(-\{0,1\}[0-9]\{1,12\}\).*/\1/p' | head -n 1
}

wait_upstream_timer() {
    local low="$1" high="$2" value deadline=$((SECONDS + step_seconds))
    while :; do
        value="$(upstream_diff_expires || true)"
        if [ -n "$value" ] && [ "$value" -gt "$low" ] && [ "$value" -le "$high" ]; then
            note "uac.reg_info diff_expires $value, expected ($low, $high]"
            return 0
        fi
        if [ "$SECONDS" -ge "$deadline" ]; then
            note "uac.reg_info diff_expires '$value' did not reach ($low, $high] within ${step_seconds}s"
            return 1
        fi
        sleep 2
    done
}

upstream_sql() {
    local account="${1:-$account_id}" user="${2:-$pbx_user}" password="${3:-$pbx_password}"
    printf "insert into edge.edge_upstream (org_id, account_id, username, auth_username, domain, realm, host, port, transport, auth_ha1, expires) values ('%s', '%s', '%s', '%s', '%s', '%s', '%s', 5060, 'udp', '%s', 300);\n" \
        "$org_id" "$account" "$user" "$user" "$account_domain" "$pbx_realm" "$pbx_domain" "$(ha1 "$user" "$pbx_realm" "$password")"
}

print_reason() {
    local file="$1" from="$2"
    if [ -f "$file" ]; then
        if grep -q '^--- SIPp exit code' "$file"; then
            sed -n '/^--- SIPp exit code/,$p' "$file" | tail -n 40 >&2
        else
            tail -n 20 "$file" >&2
        fi
    fi
    if [ -s "$report_dir/steps.log" ]; then
        tail -n +"$((from + 1))" "$report_dir/steps.log" | tail -n 60 >&2
    fi
}

without_secrets() {
    local patterns="$secrets_dir/.reason-patterns" file kept status=0
    (
        umask 077
        : >"$patterns"
        for file in "$secrets_dir"/value-*; do
            tr -d '\r\n' <"$file" >>"$patterns"
            printf '\n' >>"$patterns"
        done
    )
    if grep -q -x '' "$patterns"; then
        rm -f "$patterns"
        echo "  (not shown: a generated secret is empty)"
        return 0
    fi
    kept="$(grep -v -F -f "$patterns")" || status=$?
    rm -f "$patterns"
    if [ "$status" -gt 1 ]; then
        echo "  (not shown: grep failed with status $status)"
        return 0
    fi
    if [ -n "$kept" ]; then
        printf '%s\n' "$kept"
    fi
}

run_check() {
    local status=0
    exec 9>"$step_trace"
    BASH_XTRACEFD=9
    set -x
    "$@" || status=$?
    set +x
    unset BASH_XTRACEFD
    return "$status"
}

failure_reason() {
    local status="$1" lines last func line code
    lines="$(awk '/^\++ [A-Za-z_][A-Za-z0-9_]*:[0-9]+: / && !/^\++ (run_check|step):/ { print substr($0, 1, 300) }' "$step_trace" | tail -n 12)"
    rm -f "$step_trace"
    last="$(printf '%s\n' "$lines" | tail -n 1)"
    func="$(printf '%s\n' "$last" | sed -n -E 's/^\++ ([A-Za-z_][A-Za-z0-9_]*):([0-9]+): .*/\1/p')"
    line="$(printf '%s\n' "$last" | sed -n -E 's/^\++ ([A-Za-z_][A-Za-z0-9_]*):([0-9]+): .*/\2/p')"
    if [ -z "$func" ] || [ -z "$line" ]; then
        note "reason: the check returned $status, its trace names no command"
        return 0
    fi
    code="$(sed -n "${line}p" "${BASH_SOURCE[0]}" | sed -E 's/^[[:space:]]+//' | cut -c 1-300)"
    note "reason: the check returned $status after scripts/edge-tests.sh:$line in $func: $code"
    note "last commands of the check, with their values (a line holding a generated secret is left out):"
    note "$(printf '%s\n' "$lines" | without_secrets | sed 's/^/  /')"
}

step() {
    local title="$1" log="$2" status=0 from
    shift 2
    note "STEP $title"
    from="$(wc -l <"$report_dir/steps.log")"
    run_check "$@" || status=$?
    if [ "$status" = 0 ]; then
        rm -f "$step_trace"
        printf 'PASS  %s\n' "$title"
        return 0
    fi
    printf 'FAIL  %s\n' "$title"
    failure_reason "$status"
    print_reason "$report_dir/sipp/$log.log" "$from"
    if [ "${EDGE_KEEP_GOING:-}" = 1 ]; then
        failed_steps+=("$title")
        return 0
    fi
    exit 1
}

register_refused() {
    local name="$1" csv="$2"
    run_sipp "$name" "$edge_domain:5061" "${tls[@]}" -sf /scenarios/edge-register-refused.xml \
        -inf "/edge-secrets/$csv.csv" -key domain "$edge_domain"
}

register_once() {
    local name="$1" csv="$2"
    run_sipp "$name" "$edge_domain:5061" "${tls[@]}" -sf /scenarios/edge-register.xml \
        -inf "/edge-secrets/$csv.csv" -key domain "$edge_domain" -d 1
}

check_register_ok() {
    register_once register-a line-a
}

check_register_removed() {
    register_once register-c line-c || return 1
    printf "delete from edge.edge_line where line_user = '%s';\n" "$(line_user c)" | db >/dev/null || return 1
    register_refused removed-c line-c
}

check_register_revoked() {
    register_once register-d line-d || return 1
    printf "update device set status = 'revoked', revoked_at = now() where id = '0e1d0000-0000-4000-8000-0000000000d1';\n" | db >/dev/null || return 1
    register_refused revoked-d line-d
}

check_register_mismatch() {
    local before
    before="$(log_count "$edge" "$(registered_marker b)")"
    register_refused mismatch line-mismatch || return 1
    [ "$(log_count "$edge" "$(registered_marker b)")" = "$before" ]
}

check_mixed_case() {
    local upper output
    upper="$(line_user a | tr '[:lower:]' '[:upper:]')"
    if output="$(printf "insert into edge.edge_line (id, org_id, account_id, device_id, line_user, domain, secret_ref, ha1) values ('0e1d0000-0000-4000-8000-0000000000f2', '%s', '%s', '0e1d0000-0000-4000-8000-0000000000b1', '%s', '%s', '0e1d0000-0000-4000-8000-0000000000f3', repeat('0', 32));\n" "$org_id" "$account_id" "$upper" "$edge_domain" | db 2>&1)"; then
        note "a mixed-case line_user was accepted"
        return 1
    fi
    note "mixed-case insert: $(printf '%s\n' "$output" | grep -m 1 '^ERROR' || true)"
    printf '%s' "$output" | grep -q 'edge_line_line_user_check' || return 1
    run_probe upper case-sensitive "$edge_domain" /edge-secrets/line-a.csv
}

check_digest_domain() {
    local before pairs bad
    bad="$(db -t -A -c "select count(*) from edge.subscriber s join edge.edge_line l on l.line_user = s.username where s.ha1b is null or s.ha1b = '' or s.ha1b = s.ha1 or s.ha1b <> md5('ha1b:' || l.ha1);")" || return 1
    note "subscriber rows with a guessable ha1b: $bad"
    [ "$bad" = "0" ] || return 1
    before="$(log_count "$edge" 'the digest user name has a domain')"
    pairs="$(log_count "$edge" 'more than one set of credentials')"
    run_probe digest-domain digest-domain "$edge_domain" "$(line_user a)" || return 1
    [ "$(log_count "$edge" 'the digest user name has a domain')" -ge "$((before + 4))" ] || return 1
    [ "$(log_count "$edge" 'more than one set of credentials')" -ge "$((pairs + 2))" ]
}

check_contact_rules() {
    local raw domain
    raw="$(log_count "$edge" 'its header carries a NUL byte or a bare CR')"
    domain="$(log_count "$edge" 'its To or From domain is not the edge domain')"
    run_probe contact-rules contact-rules "$edge_domain" /edge-secrets/line-a.csv || return 1
    [ "$(log_count "$edge" 'its header carries a NUL byte or a bare CR')" -ge "$((raw + 7))" ] || return 1
    [ "$(log_count "$edge" 'its To or From domain is not the edge domain')" -ge "$((domain + 2))" ]
}

edge_error_lines_after() {
    edge_error_lines | tail -n +"$(($1 + 1))"
}

check_contact_shapes() {
    local before new
    before="$(edge_error_count)"
    run_probe contact-shapes contact-shapes "$edge_domain" /edge-secrets/line-a.csv || return 1
    sleep 1
    new="$(edge_error_lines_after "$before")"
    if [ -n "$new" ]; then
        note "ERROR lines the edge logged during the Contact shapes, after the $before it had logged before them:"
        note "$(printf '%s\n' "$new" | head -n 20)"
        return 1
    fi
}

check_malformed() {
    local malformed
    malformed="$(log_count "$edge" 'edge: malformed OPTIONS from')"
    run_probe malformed malformed "$edge_domain" || return 1
    [ "$(log_count "$edge" 'edge: malformed OPTIONS from')" -gt "$malformed" ]
}

contact_removed_marker() {
    printf 'edge: line %s had 2 contacts, removed the least recently refreshed one' "$(line_user "$1")"
}

check_contact_limit() {
    local removed
    removed="$(log_count "$edge" "$(contact_removed_marker b)")"
    run_probe contact-limit contact-limit "$edge_domain" /edge-secrets/line-b.csv || return 1
    [ "$(log_count "$edge" "$(contact_removed_marker b)")" -gt "$removed" ]
}

set_user_status() {
    printf "update app_user set status = '%s' where id = '%s';\n" "$2" "$1" | db >/dev/null
}

check_user_disabled() {
    set_user_status "$user_id" disabled || return 1
    if ! register_refused user-disabled line-a; then
        set_user_status "$user_id" active || note "could not set the lab user active again"
        return 1
    fi
    set_user_status "$user_id" active || return 1
    register_once user-enabled line-a
}

restore_user_assignment() {
    printf "insert into assignment (id, org_id, account_id, user_id) values ('%s', '%s', '%s', '%s');\n" \
        "$user_assignment_id" "$org_id" "$account_id" "$user_id" | db >/dev/null
}

check_assignment_removed() {
    printf "delete from assignment where id = '%s';\n" "$user_assignment_id" | db >/dev/null || return 1
    if ! register_refused unassigned-b line-b; then
        restore_user_assignment || note "could not restore the assignment of the lab user"
        return 1
    fi
    restore_user_assignment || return 1
    register_once assigned-b line-b
}

restore_group_member() {
    printf "insert into group_member (org_id, group_id, user_id) values ('%s', '%s', '%s');\n" \
        "$org_id" "$group_id" "$group_user_id" | db >/dev/null
}

check_group_assignment() {
    register_once group-e line-e || return 1
    printf "delete from group_member where group_id = '%s' and user_id = '%s';\n" "$group_id" "$group_user_id" | db >/dev/null || return 1
    if ! register_refused ungrouped-e line-e; then
        restore_group_member || note "could not restore the group membership of the group user"
        return 1
    fi
    restore_group_member || return 1
    register_once regrouped-e line-e
}

resume_db() {
    if [ "$(podman inspect --format '{{.State.Status}}' "$edge_db" 2>/dev/null || true)" = paused ]; then
        podman unpause "$edge_db" >/dev/null
    fi
}

check_db_frozen() {
    local status=0 since
    since="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    podman pause "$edge_db" >/dev/null || return 1
    note "database paused at $since"
    run_probe db-frozen db-frozen "$edge_domain" /edge-secrets/line-a.csv "$db_frozen_limit" || status=1
    if ! podman healthcheck run "$edge" >/dev/null 2>&1; then
        note "the edge health check failed while its database was paused"
        status=1
    fi
    note "edge log lines about the database since the pause:"
    note "$(podman logs --timestamps --since "$since" "$edge" 2>&1 | grep -i -E 'postgres|database|db_|credentials' | tail -n 20 || true)"
    resume_db || status=1
    [ "$status" = 0 ] || return 1
    register_once db-thawed line-a
}

check_per_source_cap() {
    local status=0 summary
    start_probe cap-holder "$network" per-source-cap "$edge_domain" "$connections_per_ip" || return 1
    if ! wait_ready cap-holder; then
        stop_line cap-holder
        return 1
    fi
    run_probe_as_pbx tcp-options tcp-options "$edge_ip" || status=1
    podman kill --signal INT "hail-edge-sipp-$$-cap-holder" >/dev/null 2>&1 || true
    wait_line cap-holder || status=1
    summary="$(grep '^opened' "$report_dir/sipp/cap-holder.log" || true)"
    note "one source address: $summary"
    [ "$status" = 0 ] && printf '%s' "$summary" | grep -q -E "^opened $connections_per_ip, refused \['$((connections_per_ip + 1)) \([A-Za-z]+\)'\]$"
}

check_upstream_registered() {
    local contacts
    contacts="$(pbx_contacts)" || return 1
    if [ -n "$contacts" ]; then
        note "the PBX already holds a contact for $pbx_user before the upstream row exists"
        return 1
    fi
    upstream_sql | db >/dev/null || return 1
    rpc_call uac.reg_refresh || return 1
    wait_contacts 1
}

check_pbx_single_contact() {
    local refused
    refused="$(log_count "$edge_pbx" 'will exceed max contacts of 1')"
    run_sipp pbx-direct-register "$pbx_domain:5060" -t u1 -sf /scenarios/edge-pbx-register-refused.xml \
        -key domain "$pbx_domain" -s "$pbx_user" -au "$pbx_user" -ap "$pbx_password" || return 1
    [ "$(log_count "$edge_pbx" 'will exceed max contacts of 1')" -gt "$refused" ] || return 1
    wait_contacts 1
}

check_pbx_sources() {
    if [ "$(log_count "$edge" 'edge: 2 PBX source networks from HAIL_EDGE_PBX_SOURCES')" -lt 1 ]; then
        note "the edge did not log two PBX source networks at start-up"
        return 1
    fi
    run_probe_in "$edge_db" pbx-source-first options "$edge_ip" udp 200 || return 1
    run_probe pbx-source-outside options "$edge_ip" udp 403
}

check_pbx_over_tls() {
    run_probe_as_pbx pbx-over-tls pbx-over-tls "$edge_domain" /edge-secrets/line-a.csv "$account_id"
}

check_upstream_refreshed() {
    local before
    before="$(log_count "$edge_pbx" "$pbx_line"'Expires: 120')"
    printf "update edge.edge_upstream set expires = 120, updated_at = now() where account_id = '%s';\n" "$account_id" | db >/dev/null || return 1
    rpc_call uac.reg_refresh || return 1
    wait_log "$edge_pbx" "$pbx_line"'Expires: 120' "$before" || return 1
    wait_contacts 1
}

expect_http_status() {
    local label="$1" status="$2" response="$3"
    note "$label:" "$response"
    printf '%s' "$response" | head -n 1 | grep -q " $status "
}

check_rpc_refused() {
    expect_http_status "uac.reg_dump on the RPC listener" 403 "$(edge_http 5080 '{"jsonrpc":"2.0","method":"uac.reg_dump","id":1}')" || return 1
    expect_http_status "uac.reg_reload on the RPC listener" 403 "$(edge_http 5080 '{"jsonrpc":"2.0","method":"uac.reg_reload","id":1}')" || return 1
    expect_http_status "ul.dump on the RPC listener" 403 "$(edge_http 5080 '{"jsonrpc":"2.0","method":"ul.dump","id":1}')" || return 1
    expect_http_status "uac.reg_refresh with a non-UUID parameter" 400 "$(edge_http 5080 '{"jsonrpc":"2.0","method":"uac.reg_refresh","params":["1 or 1"],"id":1}')" || return 1
    expect_http_status "ul.lookup with a parameter that is not a line name" 400 "$(edge_http 5080 '{"jsonrpc":"2.0","method":"ul.lookup","params":["a b"],"id":1}')" || return 1
    expect_http_status "uac.reg_refresh on SIP TCP 5060" 403 "$(edge_http 5060 "$(rpc_body uac.reg_refresh)" none)" || return 1
    expect_http_status "uac.reg_refresh on SIP TLS 5061" 403 "$(edge_https "$(rpc_body uac.reg_refresh)")" || return 1
    run_probe udp-http udp-http "$edge_domain"
}

check_rpc_token() {
    local denied
    denied="$(log_count "$edge" 'without a valid RPC token')"
    expect_http_status "uac.reg_refresh without a token" 401 "$(edge_http 5080 "$(rpc_body uac.reg_refresh)" none)" || return 1
    expect_http_status "uac.reg_refresh with a wrong token" 401 "$(edge_http 5080 "$(rpc_body uac.reg_refresh)" wrong)" || return 1
    expect_http_status "uac.reg_refresh with the token as Basic credentials" 401 "$(edge_http 5080 "$(rpc_body uac.reg_refresh)" basic)" || return 1
    expect_http_status "GET /metrics without a token" 401 "$(edge_http 5080 "" none "GET /metrics")" || return 1
    expect_http_status "GET /other with the token" 404 "$(edge_http 5080 "" token "GET /other")" || return 1
    [ "$(log_count "$edge" 'without a valid RPC token')" -ge "$((denied + 4))" ]
}

check_rpc_read() {
    local count=""
    rpc_call uac.reg_info || return 1
    printf '%s' "$rpc_response" | grep -q "\"l_uuid\":\"$account_id\"" || return 1
    printf '%s' "$rpc_response" | grep -q '"flags":[0-9]' || return 1
    if printf '%s' "$rpc_response" | grep -q -i -E 'auth_|password|ha1|realm|username|proxy'; then
        note "uac.reg_info returned more than the timer and state fields"
        return 1
    fi
    start_probe held-a "$network" register-hold "$edge_domain" /edge-secrets/line-a.csv "$step_seconds" || return 1
    if ! wait_ready held-a; then
        stop_line held-a
        return 1
    fi
    if rpc_call ul.lookup "$(line_user a)"; then
        count="$(printf '%s' "$rpc_response" | sed -n 's/.*"contacts":\([0-9]\{1,6\}\).*/\1/p')"
    fi
    stop_line held-a
    if [ -z "$count" ] || [ "$count" -lt 1 ]; then
        note "ul.lookup counts '$count' contacts of line a while its TLS connection is held"
        return 1
    fi
    rpc_call ul.lookup "$(line_user unknown)" || return 1
    printf '%s' "$rpc_response" | grep -q -F "{\"jsonrpc\":\"2.0\",\"result\":{\"line_user\":\"$(line_user unknown)\",\"contacts\":0},\"id\":7}"
}

check_tls_suites() {
    local weak strong
    weak="$(podman exec "$edge" bash -c 'echo | timeout 5 openssl s_client -connect 127.0.0.1:5061 -tls1_2 -cipher AES128-SHA 2>&1' || true)"
    strong="$(podman exec "$edge" bash -c 'echo | timeout 5 openssl s_client -connect 127.0.0.1:5061 -tls1_2 -cipher ECDHE-RSA-AES128-GCM-SHA256 2>&1' || true)"
    note "TLS 1.2 AES128-SHA: $(printf '%s' "$weak" | grep -E 'Cipher is|alert' | head -n 2)"
    note "TLS 1.2 ECDHE-RSA-AES128-GCM-SHA256: $(printf '%s' "$strong" | grep -E 'Cipher is' | head -n 1)"
    if printf '%s' "$weak" | grep -q 'Cipher is AES128-SHA'; then
        return 1
    fi
    printf '%s' "$strong" | grep -q 'Cipher is ECDHE-RSA-AES128-GCM-SHA256'
}

check_inbound() {
    local answer="$1" caller="$2" name="$3" before
    before="$(log_count "$edge" "$(registered_marker a)")"
    start_line "$name" line-a "$answer" || return 1
    if ! wait_log "$edge" "$(registered_marker a)" "$before"; then
        wait_line "$name" || true
        return 1
    fi
    if ! run_sipp "caller-$name" "$pbx_domain:5060" -t u1 -sf "/scenarios/$caller" \
        -inf /scenarios/users.csv -key domain "$pbx_domain" -key run "$RANDOM$RANDOM" -s "$pbx_user"; then
        wait_line "$name" || true
        return 1
    fi
    wait_line "$name"
}

check_fork() {
    local winner="$1" loser="$2" before_w before_l forked status=0
    before_w="$(log_count "$edge" "$(registered_marker "$winner")")"
    before_l="$(log_count "$edge" "$(registered_marker "$loser")")"
    forked="$(log_count "$edge" 'forked to the registered lines')"
    start_line "fork-$winner" "line-$winner" edge-line-answer.xml || return 1
    start_line "fork-$loser" "line-$loser" edge-line-cancelled.xml || return 1
    if ! wait_log "$edge" "$(registered_marker "$winner")" "$before_w" \
        || ! wait_log "$edge" "$(registered_marker "$loser")" "$before_l"; then
        stop_line "fork-$winner"
        stop_line "fork-$loser"
        return 1
    fi
    if ! run_sipp "caller-fork-$winner" "$pbx_domain:5060" -t u1 -sf /scenarios/edge-pbx-call.xml \
        -inf /scenarios/users.csv -key domain "$pbx_domain" -key run "$RANDOM$RANDOM" -s "$pbx_user"; then
        status=1
    fi
    wait_line "fork-$winner" || status=1
    wait_line "fork-$loser" || status=1
    [ "$status" = 0 ] && [ "$(log_count "$edge" 'forked to the registered lines')" -gt "$forked" ]
}

check_inbound_unavailable() {
    local before no_line unreachable no_line_after unreachable_after
    before="$(log_count "$edge_pbx" "$pbx_line"'SIP/2.0 480')"
    no_line="$(log_count "$edge" "edge: account $account_id has no registered line")"
    unreachable="$(log_count "$edge" "edge: no registered line of account $account_id could be reached")"
    run_probe dropped-line register-drop "$edge_domain" /edge-secrets/line-a.csv || return 1
    run_sipp caller-unavailable "$pbx_domain:5060" -t u1 -sf /scenarios/edge-pbx-call-unavailable.xml \
        -inf /scenarios/users.csv -key domain "$pbx_domain" -key run "$RANDOM$RANDOM" -s "$pbx_user" || return 1
    [ "$(log_count "$edge_pbx" "$pbx_line"'SIP/2.0 480')" -gt "$before" ] || return 1
    no_line_after="$(log_count "$edge" "edge: account $account_id has no registered line")"
    unreachable_after="$(log_count "$edge" "edge: no registered line of account $account_id could be reached")"
    note "edge log: 'has no registered line' $no_line -> $no_line_after, 'could be reached' $unreachable -> $unreachable_after"
    [ "$no_line_after" -gt "$no_line" ] && [ "$unreachable_after" = "$unreachable" ]
}

check_hold() {
    local byes
    byes="$(log_count "$edge_pbx" "$pbx_line"'BYE sip:hold@')"
    check_inbound edge-line-hold.xml edge-pbx-call.xml hold || return 1
    [ "$(log_count "$edge_pbx" "$pbx_line"'BYE sip:hold@')" -gt "$byes" ]
}

check_raw_replies() {
    local before dropped status=0
    before="$(log_count "$edge" "$(registered_marker a)")"
    dropped="$(log_count "$edge" 'dropping a reply from .*NUL byte or a bare CR')"
    start_probe raw-line "$network" raw-replies "$edge_domain" /edge-secrets/line-a.csv "$step_seconds" || return 1
    if ! wait_log "$edge" "$(registered_marker a)" "$before"; then
        wait_line raw-line || true
        return 1
    fi
    pbx_direct_invite raw-invite || status=1
    wait_line raw-line || status=1
    [ "$status" = 0 ] && [ "$(log_count "$edge" 'dropping a reply from .*NUL byte or a bare CR')" -ge "$((dropped + 5))" ]
}

check_alias_bye() {
    local victim status=0
    start_probe alias-line "$network" alias-bye "$edge_domain" /edge-secrets/line-a.csv "$step_seconds" || return 1
    if ! wait_ready alias-line; then
        stop_line alias-line
        return 1
    fi
    victim="$(podman logs "hail-edge-sipp-$$-alias-line" 2>/dev/null | sed -n 's/^victim uri \(sip:[^ ]*\)$/\1/p' | head -n 1)"
    if [ -z "$victim" ]; then
        note "the probe alias-line printed no victim URI"
        stop_line alias-line
        return 1
    fi
    note "BYE request URI: $victim"
    run_sipp_as_pbx alias-bye -sf /scenarios/edge-pbx-alias-bye.xml -key domain "$edge_domain" -key victim "$victim" \
        -key run "$RANDOM$RANDOM" -s "$account_id" || status=1
    wait_line alias-line || status=1
    [ "$status" = 0 ]
}

check_pbx_bye() {
    local form="$1" name="bye-$1" before status=0
    wait_no_dialogs || return 1
    before="$(log_count "$edge" "$(registered_marker a)")"
    start_line "$name" line-a edge-line-answer.xml || return 1
    if ! wait_log "$edge" "$(registered_marker a)" "$before"; then
        wait_line "$name" || note "the SIPp line $name failed too"
        return 1
    fi
    run_sipp_as_pbx "caller-$name" -sf "/scenarios/edge-pbx-bye-$form.xml" -key domain "$edge_domain" \
        -key run "$RANDOM$RANDOM" -s "$account_id" || status=1
    wait_line "$name" || status=1
    [ "$status" = 0 ] || return 1
    note "the PBX side's BYE ($form) ended the call at the PBX side and at the line, waiting for the dialog counters"
    wait_no_dialogs
}

check_stray_replies() {
    run_probe stray-reply stray-reply "$edge_domain" "$edge_domain"
}

pbx_invites() {
    log_count "$edge_pbx" "$pbx_line"'INVITE sip:9198@'
}

check_outbound() {
    local auth invites
    auth="$(log_count "$edge_pbx" "${pbx_line}Authorization: Digest username=\"$pbx_user\"")"
    invites="$(pbx_invites)"
    sipp_limit=$((long_call_seconds + step_seconds)) run_sipp outbound "$edge_domain:5061" "${tls[@]}" \
        -sf /scenarios/edge-call-long.xml -inf /edge-secrets/line-a.csv -key domain "$edge_domain" \
        -s 9198 -d "$((long_call_seconds * 1000))" || return 1
    [ "$(log_count "$edge_pbx" "${pbx_line}Authorization: Digest username=\"$pbx_user\"")" -gt "$auth" ] || return 1
    [ "$(pbx_invites)" -gt "$invites" ]
}

add_refresh_extension() {
    local line
    for line in '9195,1,Answer()' '9195,2,Wait(1)' '9195,3,Set(PJSIP_SEND_SESSION_REFRESH(invite)=)' '9195,4,Wait(3600)'; do
        podman exec "$edge_pbx" asterisk -rx "dialplan add extension $line into lab replace" >/dev/null || return 1
    done
}

check_refresh() {
    local acks byes
    add_refresh_extension || return 1
    acks="$(log_count "$edge_pbx" "$pbx_line"'ACK sip:refreshed@')"
    byes="$(log_count "$edge_pbx" "$pbx_line"'BYE sip:')"
    run_sipp refresh "$edge_domain:5061" "${tls[@]}" -sf /scenarios/edge-call-refresh.xml \
        -inf /edge-secrets/line-a.csv -key domain "$edge_domain" -s 9195 || return 1
    [ "$(log_count "$edge_pbx" "$pbx_line"'ACK sip:refreshed@')" -gt "$acks" ] || return 1
    [ "$(log_count "$edge_pbx" "$pbx_line"'BYE sip:')" -gt "$byes" ]
}

check_in_dialog_hop() {
    local nul packets knocks status=0
    nul="$(log_count "$edge" 'its header carries a NUL byte or a bare CR')"
    start_probe hop-listener "container:$edge_pbx" listen 0.0.0.0 9999 || return 1
    if ! wait_ready hop-listener; then
        stop_line hop-listener
        return 1
    fi
    run_probe in-dialog in-dialog "$edge_domain" /edge-secrets/line-a.csv 9198 "$pbx_ip" 9999 || status=1
    sleep 2
    packets="$(podman logs "hail-edge-sipp-$$-hop-listener" 2>/dev/null | grep -c '^packet' || true)"
    run_probe knock knock "$pbx_ip" 9999 || status=1
    sleep 1
    podman kill --signal INT "hail-edge-sipp-$$-hop-listener" >/dev/null 2>&1 || true
    wait_line hop-listener || status=1
    knocks="$(grep -c -E "^packet tcp connection from |^packet .*: b'knock'\$" "$report_dir/sipp/hop-listener.log" || true)"
    note "packets at $pbx_ip:9999 during the in-dialog probe: $packets; the direct knock afterwards: $knocks of 3"
    [ "$status" = 0 ] && [ "$packets" = 0 ] && [ "$knocks" = 3 ] && grep -q '^done$' "$report_dir/sipp/hop-listener.log" \
        && [ "$(log_count "$edge" 'its header carries a NUL byte or a bare CR')" -gt "$nul" ]
}

add_ringing_extension() {
    local line
    for line in '9194,1,Ringing()' '9194,2,Wait(30)' '9194,3,Hangup()'; do
        podman exec "$edge_pbx" asterisk -rx "dialplan add extension $line into lab replace" >/dev/null || return 1
    done
}

check_outbound_cancel() {
    local cancels
    add_ringing_extension || return 1
    cancels="$(log_count "$edge_pbx" "$pbx_line"'CANCEL sip:9194@')"
    run_sipp outbound-cancel "$edge_domain:5061" "${tls[@]}" -sf /scenarios/edge-call-cancel.xml \
        -inf /edge-secrets/line-a.csv -key domain "$edge_domain" -s 9194 || return 1
    [ "$(log_count "$edge_pbx" "$pbx_line"'CANCEL sip:9194@')" -gt "$cancels" ]
}

set_upstream_ha1() {
    printf "update edge.edge_upstream set auth_ha1 = %s, updated_at = now() where account_id = '%s';\n" "$1" "$account_id" | db >/dev/null
}

check_upstream_refused() {
    local failures refused status=0
    failures="$(log_count "$edge_pbx" 'Failed to authenticate')"
    refused="$(log_count "$edge" "edge: the PBX refused the credentials of account $account_id")"
    set_upstream_ha1 "md5('wrong-$RANDOM$RANDOM')" || return 1
    rpc_call uac.reg_refresh || status=1
    if [ "$status" = 0 ] && ! wait_log "$edge_pbx" 'Failed to authenticate' "$failures"; then
        status=1
    fi
    if [ "$status" = 0 ] && ! wait_upstream_timer 150 300; then
        status=1
    fi
    if [ "$status" = 0 ] && ! run_sipp upstream-refused "$edge_domain:5061" "${tls[@]}" -sf /scenarios/edge-call-refused.xml \
        -inf /edge-secrets/line-a.csv -key domain "$edge_domain" -s 9198; then
        status=1
    fi
    if [ "$status" = 0 ] && [ "$(log_count "$edge" "edge: the PBX refused the credentials of account $account_id")" -le "$refused" ]; then
        note "the line got 502 without the edge logging a refused upstream digest"
        status=1
    fi
    set_upstream_ha1 "'$(ha1 "$pbx_user" "$pbx_realm" "$pbx_password")'" || return 1
    rpc_call uac.reg_refresh || return 1
    wait_upstream_timer 0 150 || return 1
    wait_contacts 1 || return 1
    [ "$status" = 0 ]
}

check_forbidden() {
    local name="$1" domain="$2" target="$3" before
    before="$(pbx_invites)"
    run_sipp "$name" "$edge_domain:5060" -t u1 -sf /scenarios/edge-invite-forbidden.xml \
        -key domain "$domain" -s "$target" || return 1
    pbx_invites_unchanged "$before"
}

check_unauthenticated() {
    local before
    before="$(pbx_invites)"
    run_sipp unauthenticated "$edge_domain:5061" "${tls[@]}" -sf /scenarios/edge-invite-challenged.xml \
        -key domain "$edge_domain" -s 9198 || return 1
    pbx_invites_unchanged "$before"
}

check_foreign_domain() {
    local before marker
    before="$(pbx_invites)"
    marker="$(log_count "$edge" 'tried the foreign domain foreign.example')"
    run_sipp foreign-domain "$edge_domain:5061" "${tls[@]}" -sf /scenarios/edge-call-foreign.xml \
        -inf /edge-secrets/line-a.csv -key domain "$edge_domain" -s 9198 || return 1
    pbx_invites_unchanged "$before" || return 1
    [ "$(log_count "$edge" 'tried the foreign domain foreign.example')" -gt "$marker" ]
}

check_forged_in_dialog() {
    local before_messages before_byes refused_messages refused_byes
    before_messages="$(log_count "$edge_pbx" "$pbx_line"'MESSAGE sip:')"
    before_byes="$(log_count "$edge_pbx" "$pbx_line"'BYE sip:probe@')"
    refused_messages="$(log_count "$edge" 'edge: in-dialog MESSAGE from .* matches no dialog of the edge')"
    refused_byes="$(log_count "$edge" 'edge: in-dialog BYE from .* matches no dialog of the edge')"
    run_probe forged forged "$edge_domain" "$pbx_ip" || return 1
    sleep 1
    [ "$(log_count "$edge_pbx" "$pbx_line"'MESSAGE sip:')" = "$before_messages" ] || return 1
    [ "$(log_count "$edge_pbx" "$pbx_line"'BYE sip:probe@')" = "$before_byes" ] || return 1
    [ "$(log_count "$edge" 'edge: in-dialog MESSAGE from .* matches no dialog of the edge')" -gt "$refused_messages" ] || return 1
    [ "$(log_count "$edge" 'edge: in-dialog BYE from .* matches no dialog of the edge')" -gt "$refused_byes" ]
}

denied_as_edge_role() {
    local sql="$1" output
    if output="$(db -c "set role hail_edge; $sql" 2>&1)"; then
        note "hail_edge was allowed: $sql"
        return 1
    fi
    note "hail_edge refused: $sql -> $output"
    printf '%s' "$output" | grep -q 'permission denied'
}

check_role() {
    local rows
    rows="$(db -t -A -c "set role hail_edge; select count(*) from edge.subscriber;" | tail -n 1)" || return 1
    note "hail_edge reads edge.subscriber: $rows rows"
    [ "$rows" -ge 1 ] || return 1
    denied_as_edge_role "select 1 from edge.edge_line limit 1;" || return 1
    denied_as_edge_role "select 1 from edge.edge_upstream limit 1;" || return 1
    denied_as_edge_role "select 1 from device limit 1;" || return 1
    denied_as_edge_role "select 1 from secret limit 1;" || return 1
    denied_as_edge_role "create table edge.probe (id integer);" || return 1
    denied_as_edge_role "create table public.probe (id integer);"
}

auth_username_update() {
    printf "begin; update edge.edge_upstream set auth_username = %s where account_id = '%s'; rollback;\n" "$1" "$account_id" | db 2>&1
}

check_auth_username() {
    local value output
    for value in "'alice@example.com'" "repeat('a', 128)"; do
        if ! auth_username_update "$value" >/dev/null; then
            note "auth_username $value was refused"
            return 1
        fi
    done
    for value in "'a\"b'" "'a\\b'" "E'a\\nb'" "repeat('a', 129)"; do
        if output="$(auth_username_update "$value")"; then
            note "auth_username $value was accepted"
            return 1
        fi
        printf '%s' "$output" | grep -q 'edge_upstream_auth_username_check' || return 1
    done
}

check_upstream_transport() {
    local value output
    if ! output="$(printf "begin; update edge.edge_upstream set transport = 'udp' where account_id = '%s' returning 1; rollback;\n" "$account_id" | db -t -A 2>&1)"; then
        note "transport 'udp' was refused: $output"
        return 1
    fi
    printf '%s' "$output" | grep -q -x '1' || { note "no edge_upstream row to check the transport on"; return 1; }
    for value in tls tcp; do
        if output="$(printf "begin; update edge.edge_upstream set transport = '%s' where account_id = '%s'; rollback;\n" "$value" "$account_id" | db 2>&1)"; then
            note "transport '$value' was accepted"
            return 1
        fi
        printf '%s' "$output" | grep -q 'edge_upstream_transport_check' || return 1
    done
}

check_indexes() {
    local line_plan uacreg_plan
    line_plan="$(db -t -A -c "set enable_seqscan = off; explain select line_user, domain from edge.line where account_uuid = '$account_id';")" || return 1
    uacreg_plan="$(db -t -A -c "set enable_seqscan = off; explain select * from edge.uacreg where l_uuid = '$account_id';")" || return 1
    note "EXPLAIN edge.line by account_uuid:" "$line_plan"
    note "EXPLAIN edge.uacreg by l_uuid:" "$uacreg_plan"
    printf '%s' "$line_plan" | grep -q 'edge_line_account_idx' || return 1
    printf '%s' "$uacreg_plan" | grep -q 'edge_upstream_uuid_idx'
}

pbx_direct_invite() {
    run_sipp_as_pbx "$1" -sf /scenarios/edge-pbx-direct.xml -key domain "$edge_domain" -key run "$RANDOM$RANDOM" -s "$account_id"
}

set_credential_mode() {
    printf "update sip_account set credential_mode = '%s' where id = '%s';\n" "$1" "$account_id" | db >/dev/null
}

check_mode_switch() {
    local unregisters registers flags contacts
    unregisters="$(log_count "$edge_pbx" "$pbx_line"'Expires: 0')"
    set_credential_mode static || return 1
    flags="$(db -t -A -c "select flags from edge.uacreg where l_uuid = '$account_id';")" || return 1
    note "edge.uacreg flags after the switch to static mode: $flags"
    [ "$flags" = "1" ] || return 1
    rpc_call uac.reg_refresh || return 1
    rpc_call uac.reg_unregister || return 1
    wait_log "$edge_pbx" "$pbx_line"'Expires: 0' "$unregisters" || return 1
    wait_contacts 0 || return 1
    registers="$(log_count "$edge_pbx" "$pbx_line"'REGISTER sip:')"
    sleep 12
    contacts="$(pbx_contacts)" || return 1
    if [ "$(log_count "$edge_pbx" "$pbx_line"'REGISTER sip:')" != "$registers" ] || [ -n "$contacts" ]; then
        note "the edge registered the account again although it left edge mode"
        return 1
    fi
    set_credential_mode edge || return 1
    rpc_call uac.reg_refresh || return 1
    wait_contacts 1
}

check_disable_lines() {
    local before_reg forked no_line
    before_reg="$(log_count "$edge" "$(registered_marker a)")"
    start_line held line-a edge-line-answer.xml 60000 || return 1
    wait_log "$edge" "$(registered_marker a)" "$before_reg" || return 1
    printf "update edge.edge_upstream set state = 'disabled', updated_at = now() where account_id = '%s';\n" "$account_id" | db >/dev/null || return 1
    register_refused disabled-b line-b || return 1
    forked="$(log_count "$edge" 'forked to the registered lines')"
    no_line="$(log_count "$edge" "edge: account $account_id has no line")"
    pbx_direct_invite disabled-invite || return 1
    [ "$(log_count "$edge" "edge: account $account_id has no line")" -gt "$no_line" ] || return 1
    [ "$(log_count "$edge" 'forked to the registered lines')" = "$forked" ]
}

check_disable_upstream() {
    local before
    before="$(log_count "$edge_pbx" "$pbx_line"'Expires: 0')"
    rpc_call uac.reg_refresh || return 1
    rpc_call uac.reg_unregister || return 1
    wait_log "$edge_pbx" "$pbx_line"'Expires: 0' "$before" || return 1
    wait_contacts 0
}

check_remove_upstream() {
    local unknown forked
    rpc_call uac.reg_remove || return 1
    unknown="$(log_count "$edge" "edge: inbound call for unknown account $account_id")"
    forked="$(log_count "$edge" 'forked to the registered lines')"
    pbx_direct_invite removed-invite || return 1
    [ "$(log_count "$edge" "edge: inbound call for unknown account $account_id")" -gt "$unknown" ] || return 1
    [ "$(log_count "$edge" 'forked to the registered lines')" = "$forked" ] || return 1
    stop_line held
    printf "delete from edge.edge_upstream where account_id = '%s';\n" "$account_id" | db >/dev/null
}

check_call_cap() {
    local refusals invites calls=$((calls_per_account + 1)) marker
    marker="edge: account $account_id already has $calls_per_account calls through the edge"
    wait_no_dialogs || return 1
    refusals="$(log_count "$edge" "$marker")"
    invites="$(pbx_invites)"
    sipp_calls="$calls" run_sipp call-cap "$edge_domain:5061" "${tls[@]}" -sf /scenarios/edge-call-cap.xml \
        -inf /edge-secrets/line-a.csv -key domain "$edge_domain" -s 9198 -r 2 -l "$calls" || return 1
    if [ "$(log_count "$edge" "$marker")" != "$((refusals + 1))" ]; then
        note "expected exactly one call refused by the cap of $calls_per_account, the edge refused $(($(log_count "$edge" "$marker") - refusals))"
        return 1
    fi
    [ "$(pbx_invites)" -ge "$((invites + calls_per_account))" ]
}

check_pike() {
    local blocked
    blocked="$(log_count "$edge" 'edge: rate limit, dropping OPTIONS from')"
    run_probe pike pike "$edge_domain" 120 || return 1
    [ "$(log_count "$edge" 'edge: rate limit, dropping OPTIONS from')" -gt "$blocked" ] || return 1
    run_probe pike-other options "$edge_domain" tls 200
}

check_metrics() {
    local response name
    response="$(edge_http 5080 "" token "GET /metrics")"
    note "GET /metrics: $(printf '%s' "$response" | head -n 1)"
    printf '%s' "$response" | head -n 1 | grep -q ' 200 ' || return 1
    for name in registered_users 'location.contacts' active_dialogs edge_digest_blocks; do
        if ! printf '%s' "$response" | grep -q -E "$name"; then
            note "GET /metrics has no $name"
            return 1
        fi
    done
    for name in edge_forks edge_upstream_auth_failures edge_pike_blocked_requests edge_call_cap_refusals; do
        if ! printf '%s' "$response" | grep -q -E "${name}[^ ]* [1-9]"; then
            note "GET /metrics has no non-zero $name: $(printf '%s' "$response" | grep -E "$name" | head -n 2)"
            return 1
        fi
    done
}

check_digest_block() {
    local blocks marker
    marker="failed the digest check [0-9]+ times within 5 minutes"
    { printf "delete from edge.edge_upstream where account_id = '%s';\n" "$account_id"; upstream_sql; } | db >/dev/null || return 1
    register_once digest-valid-b line-b || return 1
    blocks="$(log_count "$edge" "$marker")"
    run_probe digest-block digest-block "$edge_domain" /edge-secrets/line-b.csv "$digest_attempts" "$digest_failures_block" \
        /edge-secrets/line-d.csv /edge-secrets/line-unknown.csv || return 1
    if [ "$(log_count "$edge" "$marker")" != "$((blocks + 1))" ]; then
        note "expected exactly one digest block, the edge logged $(($(log_count "$edge" "$marker") - blocks))"
        return 1
    fi
    [ "$(log_count "$edge" "failed the digest check $digest_failures_block times within 5 minutes")" -ge 1 ] || return 1
    run_probe digest-block-other options "$edge_domain" tls 200
}

check_digest_mismatch() {
    local blocks marker
    marker="failed the digest check [0-9]+ times within 5 minutes"
    blocks="$(log_count "$edge" "$marker")"
    run_probe digest-mismatch digest-mismatch "$edge_domain" /edge-secrets/line-b.csv /edge-secrets/line-a.csv \
        "$digest_attempts" "$digest_failures_block" || return 1
    if [ "$(log_count "$edge" "$marker")" != "$((blocks + 1))" ]; then
        note "expected exactly one digest block, the edge logged $(($(log_count "$edge" "$marker") - blocks))"
        return 1
    fi
    run_probe digest-mismatch-other options "$edge_domain" tls 200
}

re_quote() {
    printf '%s' "$1" | sed 's/[][\.*^$+?(){}|]/\\&/g'
}

pbx_received() {
    local mode="$1" call="$2"
    podman logs "$edge_pbx" 2>&1 | tr -d '\r' | awk -v mode="$mode" -v call="$call" '
        function flush(   i, id, low, method, branch, tagged) {
            id = ""
            for (i = 1; i <= n; i++) {
                low = tolower(lines[i])
                if (low ~ /^(call-id|i)[ \t]*:/) {
                    id = lines[i]
                    sub(/^[^:]*:[ \t]*/, "", id)
                    sub(/[ \t]+$/, "", id)
                }
            }
            if (id != call) {
                return
            }
            if (mode == "headers") {
                for (i = 1; i <= n; i++) {
                    print lines[i]
                }
                print "--"
                return
            }
            method = lines[1]
            sub(/ .*/, "", method)
            branch = "-"
            tagged = "notag"
            for (i = 2; i <= n; i++) {
                low = tolower(lines[i])
                if (branch == "-" && low ~ /^(via|v)[ \t]*:/ && match(lines[i], /branch=[^;, ]+/)) {
                    branch = substr(lines[i], RSTART + 7, RLENGTH - 7)
                }
                if (low ~ /^(to|t)[ \t]*:/ && low ~ /;[ \t]*tag=/) {
                    tagged = "tag"
                }
            }
            print method, branch, tagged
        }
        {
            text = $0
            cut = index(text, "] ")
            if (substr(text, 1, 1) == "[" && cut > 0) {
                text = substr(text, cut + 2)
            }
        }
        text ~ /^<--- / {
            if (inblock && n > 0) {
                flush()
            }
            inblock = (text ~ /^<--- Received SIP request /)
            n = 0
            next
        }
        inblock && text == "" {
            if (n > 0) {
                flush()
            }
            inblock = 0
            n = 0
            next
        }
        inblock {
            lines[++n] = text
        }
    '
}

pbx_saw_only() {
    local call="$1" user="$2" heads froms auths bad
    heads="$(pbx_received headers "$call")"
    if ! printf '%s\n' "$heads" | grep -q -E "^INVITE sip:9100@$(re_quote "$account_domain") "; then
        note "the PBX got no INVITE sip:9100@$account_domain with Call-ID $call"
        return 1
    fi
    froms="$(printf '%s\n' "$heads" | grep -i -E '^(from|f)[[:space:]]*:' || true)"
    auths="$(printf '%s\n' "$heads" | grep -i -E '^(authorization|proxy-authorization)[[:space:]]*:' || true)"
    note "From at the PBX for Call-ID $call: $(printf '%s\n' "$froms" | sed -E 's/;tag=.*//' | sort -u | tr '\n' ' ')"
    note "credentials at the PBX for Call-ID $call: $(printf '%s\n' "$auths" | sed -E 's/(nonce|response|cnonce|opaque)="[^"]*"/\1="..."/g' | sort -u | tr '\n' ' ')"
    if [ -z "$froms" ] || printf '%s\n' "$froms" | grep -v -E "^From: *<sip:$(re_quote "$user")@$(re_quote "$account_domain")>;tag=" | grep -q .; then
        note "a From at the PBX is not <sip:$user@$account_domain>"
        return 1
    fi
    if [ -z "$auths" ] || printf '%s\n' "$auths" | grep -v -E "^Authorization: Digest username=\"$(re_quote "$user")\", realm=\"$(re_quote "$pbx_realm")\", " | grep -q .; then
        note "a credentials header at the PBX is not the edge's digest for $user"
        return 1
    fi
    bad="$(printf '%s\n' "$heads" | grep -i -E '^(p-asserted-identity|p-preferred-identity|remote-party-id|diversion|history-info|referred-by|p-called-party-id|identity|p-charging-vector|replaces|join|target-dialog|route)[[:space:]]*:|evil\.example' || true)"
    if [ -n "$bad" ]; then
        note "headers of the line reached the PBX: $bad"
        return 1
    fi
    bad="$(printf '%s\n' "$heads" | grep -i -E ';[[:space:]]*vs[ft][[:space:]]*=' || true)"
    if [ -n "$bad" ]; then
        note "a request at the PBX carries the original From or To of the line in a vsf or vst parameter: $(printf '%s\n' "$bad" | sed -E 's/(;[[:space:]]*[Vv][Ss][FfTt][[:space:]]*=)[^;>, ]*/\1.../g' | tr '\n' ' ')"
        return 1
    fi
}

probe_call_id() {
    sed -n 's/^call-id \([0-9a-f]\{12\}\)$/\1/p' "$report_dir/sipp/$1.log" | head -n 1
}

check_line_headers() {
    local call
    run_probe dirty call-out "$edge_domain" /edge-secrets/line-a.csv 9100 dirty 404 || return 1
    call="$(probe_call_id dirty)"
    [ -n "$call" ] || return 1
    pbx_saw_only "$call" "$pbx_user" || return 1
    run_probe foreign-user call-out "$edge_domain" /edge-secrets/line-a.csv 9100 foreign-user 407 || return 1
    call="$(probe_call_id foreign-user)"
    [ -n "$call" ] || return 1
    if [ -n "$(pbx_received headers "$call")" ]; then
        note "the PBX got a request with Call-ID $call of the foreign From user"
        return 1
    fi
}

dialog_counts() {
    local metrics active early
    metrics="$(edge_http 5080 "" token "GET /metrics" | tr -d '\r')"
    active="$(printf '%s\n' "$metrics" | awk '$1 ~ /(^|_)active_dialogs([{].*[}])?$/ && $2 ~ /^[0-9]+$/ && !seen {print $2; seen = 1}')"
    early="$(printf '%s\n' "$metrics" | awk '$1 ~ /(^|_)early_dialogs([{].*[}])?$/ && $2 ~ /^[0-9]+$/ && !seen {print $2; seen = 1}')"
    if [ -z "$active" ] || [ -z "$early" ]; then
        note "GET /metrics has no active_dialogs or early_dialogs value: $(printf '%s\n' "$metrics" | grep -E 'dialogs' | head -n 4 | tr '\n' ' ')"
        return 1
    fi
    printf '%s %s\n' "$active" "$early"
}

wait_no_dialogs() {
    local counts deadline=$((SECONDS + step_seconds))
    while :; do
        counts="$(dialog_counts)" || return 1
        if [ "$counts" = "0 0" ]; then
            return 0
        fi
        if [ "$SECONDS" -ge "$deadline" ]; then
            note "the edge still counts active and early dialogs '$counts' ${step_seconds}s after the earlier calls ended"
            return 1
        fi
        sleep 1
    done
}

check_no_dialogs() {
    wait_no_dialogs
}

check_plain_device() {
    local pattern before after
    pattern='edge: refusing (REGISTER|INVITE|OPTIONS|CANCEL) over (udp|tcp) from [0-9.]+, not a PBX source'
    before="$(log_count "$edge" "$pattern")"
    run_probe plain-device plain-device "$edge_domain" || return 1
    sleep 1
    after="$(log_count "$edge" "$pattern")"
    note "edge log lines refusing a device request over udp or tcp: $before -> $after"
    [ "$after" = "$((before + 8))" ]
}

check_plain_in_dialog() {
    local name=plain-dialog call first="" second="" third="" summary status=0 pattern refused refused_after
    pattern='edge: refusing in-dialog (INVITE|BYE) over (udp|tcp) from [0-9.]+, not a PBX source'
    refused="$(log_count "$edge" "$pattern")"
    start_probe "$name" "$network" plain-in-dialog "$edge_domain" /edge-secrets/line-a.csv 9198 "$step_seconds" || return 1
    if ! wait_ready "$name" "call up"; then
        stop_line "$name"
        return 1
    fi
    call="$(podman logs "hail-edge-sipp-$$-$name" 2>/dev/null | sed -n 's/^call-id \([0-9a-f]\{12\}\)$/\1/p' | head -n 1)"
    first="$(dialog_counts)" || status=1
    podman kill --signal USR1 "hail-edge-sipp-$$-$name" >/dev/null 2>&1 || status=1
    wait_ready "$name" "forged done" || status=1
    second="$(dialog_counts)" || status=1
    podman kill --signal USR1 "hail-edge-sipp-$$-$name" >/dev/null 2>&1 || status=1
    wait_line "$name" || status=1
    third="$(dialog_counts)" || status=1
    refused_after="$(log_count "$edge" "$pattern")"
    summary="$(pbx_received summary "$call")"
    note "active and early dialogs: '$first' with the call up, '$second' after the forged requests, '$third' after the line's BYE"
    note "edge log lines refusing an in-dialog request over udp or tcp: $refused -> $refused_after"
    note "requests with Call-ID $call at the PBX: $(printf '%s\n' "$summary" | sort | uniq -c | tr -s ' ' | tr '\n' ';')"
    [ "$status" = 0 ] && [ -n "$call" ] || return 1
    [ "$refused_after" = "$((refused + 4))" ] || return 1
    first="${first%% *}"
    second="${second%% *}"
    third="${third%% *}"
    [ "$first" -ge 1 ] && [ "$second" = "$first" ] && [ "$third" = "$((first - 1))" ] || return 1
    [ "$(printf '%s\n' "$summary" | awk '$1 == "BYE" {print $2}' | sort -u | grep -c . || true)" = 1 ] || return 1
    [ "$(printf '%s\n' "$summary" | awk '$1 == "INVITE" && $3 == "tag"' | grep -c . || true)" = 0 ]
}

pbx_invites_unchanged() {
    local before="$1" now
    now="$(pbx_invites)"
    note "INVITE sip:9198@ lines at the PBX: $before before, $now after"
    [ "$before" -ge 1 ] && [ "$now" = "$before" ]
}

pbx_busy_call() {
    run_sipp_as_pbx "$1" -sf /scenarios/edge-pbx-busy.xml -key domain "$edge_domain" -key run "$RANDOM$RANDOM" -s "$2"
}

fork_excluded() {
    local name="$1" held="$2" control="$3" change="$4" restore="$5" forked log status=0
    log="$report_dir/sipp/$name.log"
    forked="$(log_count "$edge" 'forked to the registered lines')"
    start_probe "$name" "$network" watch "$edge_domain" "$((step_seconds * 2))" 9100 \
        "/edge-secrets/line-$held.csv" "/edge-secrets/line-$control.csv" || return 1
    if ! wait_ready "$name"; then
        stop_line "$name"
        return 1
    fi
    if ! printf '%s\n' "$change" | db >/dev/null; then
        stop_line "$name"
        return 1
    fi
    pbx_busy_call "$name-call" "$account_id" || status=1
    podman kill --signal INT "hail-edge-sipp-$$-$name" >/dev/null 2>&1 || true
    wait_line "$name" || status=1
    if ! printf '%s\n' "$restore" | db >/dev/null; then
        note "could not undo: $change"
        status=1
    fi
    note "$(grep -E ' got [0-9]+ INVITE| outbound: ' "$log" | tr '\n' ';' || true)"
    [ "$status" = 0 ] || return 1
    grep -q -x -F "line-$held got 0 INVITE, to -" "$log" || return 1
    grep -q -x -F "line-$control got 1 INVITE, to $account_id" "$log" || return 1
    grep -q -E "^line-$held outbound: SIP/2\.0 407 " "$log" || return 1
    grep -q -E "^line-$control outbound: SIP/2\.0 404 " "$log" || return 1
    [ "$(log_count "$edge" 'forked to the registered lines')" -gt "$forked" ]
}

check_fork_revoked() {
    fork_excluded fork-revoked a e \
        "update device set status = 'revoked', revoked_at = now() where id = '0e1d0000-0000-4000-8000-0000000000a1';" \
        "update device set status = 'active', revoked_at = null where id = '0e1d0000-0000-4000-8000-0000000000a1';"
}

check_fork_disabled() {
    fork_excluded fork-disabled a e \
        "update app_user set status = 'disabled' where id = '$user_id';" \
        "update app_user set status = 'active' where id = '$user_id';"
}

check_fork_unassigned() {
    fork_excluded fork-unassigned a e \
        "delete from assignment where id = '$user_assignment_id';" \
        "insert into assignment (id, org_id, account_id, user_id) values ('$user_assignment_id', '$org_id', '$account_id', '$user_id');"
}

check_fork_ungrouped() {
    fork_excluded fork-ungrouped e a \
        "delete from group_member where group_id = '$group_id' and user_id = '$group_user_id';" \
        "insert into group_member (org_id, group_id, user_id) values ('$org_id', '$group_id', '$group_user_id');"
}

check_wide_fork() {
    local name forked log status=0 csvs=()
    log="$report_dir/sipp/wide-fork.log"
    forked="$(log_count "$edge" 'forked to the registered lines')"
    db <"$secrets_dir/group-lines.sql" >/dev/null || return 1
    for name in "${group_lines[@]}"; do
        csvs+=("/edge-secrets/line-$name.csv")
    done
    if ! start_probe wide-fork "$network" watch "$edge_domain" "$((step_seconds * 2))" - "${csvs[@]}" \
        || ! wait_ready wide-fork; then
        stop_line wide-fork
        status=1
    else
        pbx_busy_call wide-fork-call "$account_id" || status=1
        podman kill --signal INT "hail-edge-sipp-$$-wide-fork" >/dev/null 2>&1 || true
        wait_line wide-fork || status=1
    fi
    if ! printf "delete from device where id::text like '%s%%';\n" "$group_device_prefix" | db >/dev/null; then
        note "could not remove the group lines"
        status=1
    fi
    note "$(grep -E ' got [0-9]+ INVITE' "$log" | tr '\n' ';' || true)"
    [ "$status" = 0 ] || return 1
    for name in "${group_lines[@]}"; do
        grep -q -x -F "line-$name got 1 INVITE, to $account_id" "$log" || return 1
    done
    [ "$(log_count "$edge" 'forked to the registered lines')" -gt "$forked" ]
}

check_account_y_upstream() {
    upstream_sql "$account_y_id" "$pbx_user_y" "$pbx_password_y" | db >/dev/null || return 1
    rpc_call uac.reg_refresh "$account_y_id" || return 1
    wait_contacts 1 "$pbx_user_y" "$account_y_id" || return 1
    wait_contacts 1
}

check_account_isolation() {
    local log status=0
    log="$report_dir/sipp/accounts-lines.log"
    start_probe accounts-lines "$network" watch "$edge_domain" "$((step_seconds * 2))" - \
        /edge-secrets/line-a.csv /edge-secrets/line-y.csv || return 1
    if ! wait_ready accounts-lines; then
        stop_line accounts-lines
        return 1
    fi
    pbx_busy_call accounts-call-x "$account_id" || status=1
    pbx_busy_call accounts-call-y "$account_y_id" || status=1
    podman kill --signal INT "hail-edge-sipp-$$-accounts-lines" >/dev/null 2>&1 || true
    wait_line accounts-lines || status=1
    note "$(grep -E ' got [0-9]+ INVITE' "$log" | tr '\n' ';' || true)"
    [ "$status" = 0 ] || return 1
    grep -q -x -F "line-a got 1 INVITE, to $account_id" "$log" || return 1
    grep -q -x -F "line-y got 1 INVITE, to $account_y_id" "$log"
}

check_account_identity() {
    local call marker before
    marker="edge: line $(line_user y) calls out through account $account_y_id"
    before="$(log_count "$edge" "$marker")"
    run_probe accounts-out call-out "$edge_domain" /edge-secrets/line-y.csv 9100 plain 404 || return 1
    call="$(probe_call_id accounts-out)"
    [ -n "$call" ] || return 1
    [ "$(log_count "$edge" "$marker")" -gt "$before" ] || return 1
    pbx_saw_only "$call" "$pbx_user_y"
}

check_account_cap() {
    local x_marker y_marker x_before y_before x_after y_after
    x_marker="edge: account $account_id already has $calls_per_account calls through the edge"
    y_marker="edge: account $account_y_id already has [0-9]+ calls through the edge"
    wait_no_dialogs || return 1
    x_before="$(log_count "$edge" "$x_marker")"
    y_before="$(log_count "$edge" "$y_marker")"
    run_probe accounts-cap cap-accounts "$edge_domain" /edge-secrets/line-a.csv /edge-secrets/line-y.csv \
        9198 9100 "$((calls_per_account + 1))" || return 1
    x_after="$(log_count "$edge" "$x_marker")"
    y_after="$(log_count "$edge" "$y_marker")"
    note "cap refusals: account $account_id $x_before -> $x_after, account $account_y_id $y_before -> $y_after"
    [ "$x_after" = "$((x_before + 1))" ] && [ "$y_after" = "$y_before" ]
}

cmd_run() {
    : >"$report_dir/steps.log"
    step "1 upstream: a line cannot register while its account has no edge_upstream row" early-b \
        register_refused early-b line-b
    step "1 upstream: one contact at the PBX, from the edge, after uac.reg_refresh" none check_upstream_registered
    step "1 upstream: the PBX allows one contact for the extension, a direct REGISTER is refused with 403 and the edge's contact stays the only one" pbx-direct-register check_pbx_single_contact
    step "1 upstream: changed row registered again after uac.reg_refresh" none check_upstream_refreshed
    step "1 upstream: RPC refuses other methods and bad input, SIP listeners refuse HTTP, no HTTP over UDP" udp-http check_rpc_refused
    step "1 upstream: RPC and /metrics answer 401 without the bearer token, with a wrong one and with Basic credentials" none check_rpc_token
    step "1 upstream: TLS listener refuses non-ECDHE suites" none check_tls_suites
    step "1 upstream: one source address gets ${connections_per_ip} TLS connections and not one more, the PBX's OPTIONS over TCP is answered meanwhile" cap-holder check_per_source_cap
    step "1 upstream: two CIDR blocks in HAIL_EDGE_PBX_SOURCES, UDP OPTIONS from the first is answered as the PBX (200), from outside both 403" pbx-source-outside check_pbx_sources
    step "1 upstream: from the PBX address over TLS 5061 the edge treats the sender as a device: a line REGISTER gets 200, an INVITE to the account gets 407" pbx-over-tls check_pbx_over_tls
    step "2 register: right password over TLS, 200, granted expiry 600 s" register-a check_register_ok
    step "2 register: uac.reg_info returns only timer and state fields, ul.lookup counts the contacts of a line and 0 for an unknown one" none check_rpc_read
    step "2 register: wrong password refused" wrong register_refused wrong line-wrong
    step "2 register: unknown user refused" unknown register_refused unknown line-unknown
    step "2 register: line removed from edge_line refused" removed-c check_register_removed
    step "2 register: line of a revoked device refused" revoked-d check_register_revoked
    step "2 register: line a's credentials under line b's AOR refused" mismatch check_register_mismatch
    step "2 register: mixed-case line_user refused by the database; the line gets 200 and its upper-cased user with the line's own HA1 gets 401" upper check_mixed_case
    step "2 register: digest user name <line>@<domain> refused (403), and with a second credentials header (400)" digest-domain check_digest_domain
    step "2 register: NUL or bare CR in a header refused (four REGISTER placements, three INVITEs), foreign To/From domain 403, received/alias/display-name spellings stored as the edge's own contact, the Hail client's REGISTER shape gets expires=600" contact-rules check_contact_rules
    step "2 register: every branch of the line Contact rule (user, host, port, scheme, display name, header count, expires) binds the rebuilt Contact or answers 400, expires=0 removes the binding, no new ERROR line in the edge log" contact-shapes check_contact_shapes
    step "2 register: a request that fails the sanity check gets 400, a CANCEL that matches no transaction gets 481" malformed check_malformed
    step "2 register: a third connection of one line replaces the least recently refreshed of its two contacts" contact-limit check_contact_limit
    step "2 register: the device's user disabled, its line refused; enabled again, it registers" user-disabled check_user_disabled
    step "2 register: the account's assignment to the user removed, its line refused; restored, it registers" unassigned-b check_assignment_removed
    step "2 register: a line assigned through a group registers, refused once the user leaves the group, registers when the user is back" ungrouped-e check_group_assignment
    step "2 register: database paused, a REGISTER with a digest gets 503 with Retry-After 30 within ${db_frozen_limit} s, the health check and another client's OPTIONS pass, the line registers after unpause" db-frozen check_db_frozen
    step "3 inbound: the line rings and answers, the PBX side hangs up through the edge" caller-answer \
        check_inbound edge-line-answer.xml edge-pbx-call.xml answer
    step "3 inbound: re-INVITE through the edge, in-dialog MESSAGE refused, the line hangs up" caller-hangup \
        check_inbound edge-line-hangup.xml edge-pbx-call-hold.xml hangup
    step "3 inbound: the line holds the call with a re-INVITE from a new Contact, the PBX's BYE reaches it there" caller-hold check_hold
    step "3 inbound: two lines ring, line b answers, line a is cancelled" caller-fork-b check_fork b a
    step "3 inbound: two lines ring, line a answers, line b is cancelled" caller-fork-a check_fork a b
    step "3 inbound: the line's 180 and 200 carry a Record-Route of its own, the PBX gets only the edge's route set and its ACK and BYE reach the line" caller-line-rr \
        check_inbound edge-line-answer-rr.xml edge-pbx-call.xml line-rr
    step "3 inbound: a BYE whose request URI and alias name another TLS connection reaches the dialog's own line, the other connection gets nothing" alias-line check_alias_bye
    step "3 inbound: the PBX side's BYE without a Route header reaches the line, then the edge counts no active or early dialog" caller-bye-no-route \
        check_pbx_bye no-route
    step "3 inbound: the PBX side's BYE whose only Route names a third-party host reaches the line, then the edge counts no active or early dialog" caller-bye-foreign-route \
        check_pbx_bye foreign-route
    step "3 inbound: the PBX side's BYE with the edge's route set in reversed order reaches the line, then the edge counts no active or early dialog" caller-bye-reversed-route \
        check_pbx_bye reversed-route
    step "3 inbound: the PBX side's BYE whose edge Route entries carry a changed did parameter reaches the line, then the edge counts no active or early dialog" caller-bye-changed-did \
        check_pbx_bye changed-did
    step "3 inbound: the line's 180 and 200 with a NUL or a bare CR (second Contact with an alias, P-Asserted-Identity) are dropped, the PBX gets 480 and the line no ACK" raw-invite check_raw_replies
    step "3 inbound: the line registered and closed its TLS connection, the edge skips the contact of the closed connection and answers 480 without a branch" caller-unavailable check_inbound_unavailable
    step "3 inbound: line a's device revoked while it holds a registration, the PBX's call rings only line e, line a's own INVITE gets 407" fork-revoked check_fork_revoked
    step "3 inbound: line a's user disabled while it holds a registration, the PBX's call rings only line e, line a's own INVITE gets 407" fork-disabled check_fork_disabled
    step "3 inbound: line a's assignment removed while it holds a registration, the PBX's call rings only line e, line a's own INVITE gets 407" fork-unassigned check_fork_unassigned
    step "3 inbound: the group user leaves the group while group-assigned line e holds a registration, the PBX's call rings only line a, line e's own INVITE gets 407" fork-ungrouped check_fork_ungrouped
    step "3 inbound: ${#group_lines[@]} group-assigned lines registered at once all get the PBX's INVITE" wide-fork check_wide_fork
    step "3 inbound: once the inbound calls have ended the edge counts no active or early dialog, none of them keeps a slot of the call cap" none check_no_dialogs
    step "4 outbound: ${long_call_seconds} s call, authenticated upstream by the edge, the PBX saw the INVITE" outbound check_outbound
    step "4 outbound: a line's INVITE with identity, diversion, Replaces, Join, Target-Dialog, preloaded Route and Record-Route headers, a foreign From display name and host and its own Proxy-Authorization reaches the PBX without them, From <sip:$pbx_user@$account_domain> and only the edge's digest; a foreign From user gets 407 and nothing reaches the PBX" dirty check_line_headers
    step "4 outbound: the PBX refreshes the call with a re-INVITE, its ACK reaches the line's new Contact, the line hangs up" refresh check_refresh
    step "4 outbound: in-dialog INFO towards PBX-host port 9999 (udp, tcp) goes to the dialog's PBX hop, nothing reaches 9999, a NUL Contact gets 400" in-dialog check_in_dialog_hop
    step "4 outbound: the line cancels a ringing call, the PBX gets the CANCEL and the line 487" outbound-cancel check_outbound_cancel
    step "4 outbound: the PBX refuses the edge's digest, its REGISTER retry waits reg_retry_interval, a line's call gets 502 and never the PBX's challenge; registered again with the right HA1" upstream-refused check_upstream_refused
    step "4 outbound: once the outbound calls have ended the edge counts no active or early dialog, none of them keeps a slot of the call cap" none check_no_dialogs
    step "5 refuse: INVITE from outside the PBX set, 403" pbx-spoof \
        check_forbidden pbx-spoof "$edge_domain" "$account_id"
    step "5 refuse: plain-transport INVITE from a non-PBX source towards the PBX, 403" relay-udp \
        check_forbidden relay-udp "$pbx_domain" 9198
    step "5 refuse: INVITE without credentials challenged, nothing relayed" unauthenticated check_unauthenticated
    step "5 refuse: line calling a foreign domain, 403 by the domain rule, nothing relayed" foreign-domain check_foreign_domain
    step "5 refuse: in-dialog requests outside a dialog of the edge, 481, nothing relayed" forged check_forged_in_dialog
    step "5 refuse: stray 200, 180 and 486 over UDP and TLS are not relayed to their second Via" stray-reply check_stray_replies
    step "5 refuse: REGISTER, INVITE, OPTIONS and CANCEL over UDP and TCP 5060 from a non-PBX source are device requests and get 403" plain-device check_plain_device
    step "5 refuse: re-INVITE and BYE with a live dialog's Route and tags over UDP and TCP 5060 from a non-PBX source get 403, the dialog stays active and the PBX gets only the line's BYE over TLS" plain-dialog check_plain_in_dialog
    step "6 database: hail_edge reads only the views, not base tables, and cannot create tables" none check_role
    step "6 database: the view lookups use the expression indexes" none check_indexes
    step "6 database: edge_upstream.transport takes udp only, tls and tcp are refused" none check_upstream_transport
    step "6 database: auth_username takes user@domain and 128 characters, refuses quote, backslash, control characters and 129" none check_auth_username
    step "7 abuse: $((calls_per_account + 1)) calls of one account at once, the edge connects ${calls_per_account} and answers the next 486" call-cap check_call_cap
    step "7 abuse: a burst of OPTIONS from one source is cut by pike, another source is answered" pike check_pike
    step "7 abuse: GET /metrics with the token lists contacts, dialogs and the edge counters, the counters of earlier steps are non-zero" none check_metrics
    step "7 accounts: a second account (extension $pbx_user_y) gets its edge_upstream row and registers at the PBX next to the first" none check_account_y_upstream
    step "7 accounts: a PBX call to each account rings only the line of that account" accounts-lines check_account_isolation
    step "7 accounts: line y calls out as $pbx_user_y with the digest of $pbx_user_y" accounts-out check_account_identity
    step "7 accounts: ${calls_per_account} calls of account $pbx_user fill its cap, the next gets 486 while a call of account $pbx_user_y reaches the PBX" accounts-cap check_account_cap
    step "8 stop: account switched out of edge mode with an active upstream row, the edge unregisters and does not register again" none check_mode_switch
    step "8 stop: state disabled, lines refused, PBX INVITE gets 480 without a fork" disabled-invite check_disable_lines
    step "8 stop: uac.reg_refresh and uac.reg_unregister, the PBX drops the contact" none check_disable_upstream
    step "8 stop: uac.reg_remove, PBX INVITE gets 404 without a fork" removed-invite check_remove_upstream
    step "9 abuse: ${digest_attempts} REGISTERs each of a revoked and an unknown line do not block their source, ${digest_attempts} wrong passwords of a valid line do after ${digest_failures_block}, another source is answered" digest-block check_digest_block
    step "9 abuse: ${digest_attempts} REGISTERs under line b's AOR with line a's valid digest block their source after ${digest_failures_block}, another source is answered" digest-mismatch check_digest_mismatch
    if [ "${#failed_steps[@]}" -gt 0 ]; then
        printf '\n%d step(s) failed:\n' "${#failed_steps[@]}"
        printf 'FAILED  %s\n' "${failed_steps[@]}"
        return 1
    fi
}

save_logs() {
    local name
    logs_saved=1
    mkdir -p "$report_dir/lab-logs"
    for name in "$edge" "$edge_db"; do
        podman logs --timestamps "$name" >"$report_dir/lab-logs/$name.log" 2>&1 || true
    done
    podman logs --timestamps "$edge_pbx" 2>&1 \
        | sed -E 's/(inline:)[A-Za-z0-9+\/=]+/\1REDACTED/g' >"$report_dir/lab-logs/$edge_pbx.log" || true
}

scrub_check() {
    local patterns="$secrets_dir/.patterns" file found status
    if [ ! -d "$secrets_dir" ] || [ ! -d "$report_dir" ]; then
        return 0
    fi
    (
        umask 077
        : >"$patterns"
        for file in "$secrets_dir"/value-*; do
            tr -d '\r\n' <"$file" >>"$patterns"
            printf '\n' >>"$patterns"
        done
    )
    if grep -q -x '' "$patterns"; then
        rm -f "$patterns"
        echo "scrub check: a generated secret is empty" >&2
        return 1
    fi
    if found="$(grep -rlFf "$patterns" "$report_dir")"; then
        status=0
    else
        status=$?
    fi
    rm -f "$patterns"
    if [ "$status" -gt 1 ]; then
        echo "scrub check: grep failed on $report_dir (status $status)" >&2
        return 1
    fi
    if [ -n "$found" ]; then
        printf '%s\n' "$found" | while read -r file; do
            rm -f "$file"
            echo "removed $file: it held a generated secret" >&2
        done
        return 1
    fi
}

cmd_down() {
    local id name attached status=0
    resume_db || true
    for id in $(podman ps -aq --filter "name=hail-edge-sipp-" 2>/dev/null); do
        podman rm -f -v --time 1 "$id" >/dev/null 2>&1 || true
    done
    for name in "$edge" "$edge_db" "$edge_pbx"; do
        if podman container exists "$name" && ! podman rm -f -v --time 5 "$name" >/dev/null; then
            echo "warning: podman could not remove $name" >&2
            status=1
        fi
    done
    if grep -qx edge-network "$owned_file" 2>/dev/null && podman network exists "$network"; then
        attached="$(podman ps -a --filter "network=$network" --format '{{.Names}}')"
        if [ -n "$attached" ]; then
            echo "leaving $network in place; still used by: $attached" >&2
        elif ! podman network rm "$network" >/dev/null; then
            echo "warning: podman could not remove network $network" >&2
            status=1
        fi
    fi
    rm -f "$owned_file"
    rm -rf "$secrets_dir"
    return "$status"
}

finish() {
    local status=$?
    trap - EXIT
    if ! resume_db; then
        echo "could not unpause $edge_db" >&2
        status=1
    fi
    if [ "$status" -ne 0 ] && [ "$logs_saved" -eq 0 ] && [ -d "$report_dir" ]; then
        save_logs
    fi
    if ! scrub_check; then
        status=1
    fi
    if ! cmd_down; then
        echo "removing the edge lab failed" >&2
        status=1
    fi
    if [ "$status" -ne 0 ]; then
        echo "edge tests failed; logs in $report_dir" >&2
    fi
    release_lock
    exit "$status"
}

leave() {
    release_lock
}

case "${1:-}" in
    "")
        take_lock
        trap finish EXIT
        trap 'exit 130' INT
        trap 'exit 143' TERM
        cmd_up
        cmd_run
        echo "all edge checks passed"
        ;;
    down)
        take_lock
        trap leave EXIT
        cmd_down
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
