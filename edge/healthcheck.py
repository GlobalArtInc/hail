import ipaddress
import os
import socket
import ssl
import sys
import uuid


def target(listen):
    host = listen.strip()
    if host.startswith("[") and host.endswith("]"):
        host = host[1:-1]
    if not host:
        return "127.0.0.1"
    try:
        address = ipaddress.ip_address(host)
    except ValueError:
        return host
    if address.is_unspecified:
        return "::1" if address.version == 6 else "127.0.0.1"
    return str(address)


def check():
    host = target(os.environ.get("HAIL_EDGE_LISTEN_IP", ""))
    domain = os.environ["HAIL_EDGE_DOMAIN"]
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.check_hostname = False
    context.verify_mode = ssl.CERT_NONE
    with socket.create_connection((host, 5061), timeout=2) as raw:
        with context.wrap_socket(raw, server_hostname=domain) as conn:
            address, port = conn.getsockname()[:2]
            address = address.split("%", 1)[0]
            if ":" in address:
                address = "[%s]" % address
            token = uuid.uuid4().hex
            conn.sendall(
                (
                    "OPTIONS sip:%s SIP/2.0\r\n"
                    "Via: SIP/2.0/TLS %s:%d;branch=z9hG4bK%s;rport\r\n"
                    "Max-Forwards: 70\r\n"
                    "From: <sip:health@%s>;tag=%s\r\n"
                    "To: <sip:%s>\r\n"
                    "Call-ID: %s\r\n"
                    "CSeq: 1 OPTIONS\r\n"
                    "Content-Length: 0\r\n\r\n"
                    % (domain, address, port, token, domain, token[:8], domain, token)
                ).encode()
            )
            data = b""
            while b"\r\n" not in data and len(data) < 4096:
                chunk = conn.recv(4096)
                if not chunk:
                    break
                data += chunk
    return data.startswith(b"SIP/2.0 200 ")


try:
    healthy = check()
except (OSError, KeyError, ValueError):
    healthy = False
sys.exit(0 if healthy else 1)
