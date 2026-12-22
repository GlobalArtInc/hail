#!/usr/bin/env python3
import re
import sys
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent.parent
DEPLOY = ROOT / "deploy"
SECRET_NAME = re.compile(r"(PASSWORD|KEK|DATABASE_URL|TOKEN|SECRET)", re.IGNORECASE)
FILE_SETTING = re.compile(r"_FILES?$")
DIGEST = re.compile(r"@sha256:[0-9a-f]{64}$")
SERVER_UID = "65532"
MIN_STOP_SECS = 40
POSTGRES_CAPS = {"CHOWN", "DAC_OVERRIDE", "FOWNER", "SETGID", "SETUID"}
SECRET_CONSUMERS = {
    "postgres_password": {"postgres"},
    "database_url": {"server", "admin-init", "cli"},
    "kek": {"server", "admin-init", "cli"},
    "kek_previous": {"server", "cli"},
    "admin_password": {"admin-init"},
}
QUADLET_SECRETS = {
    "hail-postgres.container": {"hail-postgres-password"},
    "hail-server.container": {"hail-database-url", "hail-kek"},
    "hail-sip-edge.container": {
        "hail-sip-edge-pgpass",
        "hail-sip-edge-db-ca",
        "hail-sip-edge-tls-cert",
        "hail-sip-edge-tls-key",
        "hail-sip-edge-upstream-ca",
        "hail-sip-edge-rpc-token",
    },
}
QUADLET_NETWORKS = {
    "hail-postgres.container": {"hail-backend.network"},
    "hail-server.container": {"hail-backend.network", "hail-edge.network"},
    "hail-sip-edge.container": {"host"},
}
QUADLET_READ_ONLY_TMPFS = {
    "hail-sip-edge.container": {"/etc/kamailio"},
}
QUADLET_IMAGE_FILES = {
    "hail-server.container": ROOT / "deploy" / "Containerfile.server",
    "hail-sip-edge.container": ROOT / "edge" / "Containerfile",
}
QUADLET_ROOT_EXCEPTIONS = {
    "hail-postgres.container": "the upstream PostgreSQL image starts as root to prepare its data directory and then drops to postgres",
    "hail-sip-edge.container": "edge/Containerfile sets no USER: the interop lab mounts the edge secrets as files only the container root can read and the unit's Podman secrets carry no uid; see edge/README.md, Known limits",
}
ROOT_USERS = ("0", "root")
SECRETLESS_ENV_EXAMPLES = {"sip-edge.env.example"}
SECRET_LOOKING_KEY = re.compile(r"(TOKEN|PASSWORD|SECRET|KEY|KEK|HA1|DATABASE_URL)", re.IGNORECASE)
CREDENTIALS_IN_URL = re.compile(r"://[^/@\s]*:[^/@\s]*@")
GUIDE_PHRASES = {
    "2. Requirements": ["only with rootless Podman", "use Quadlet"],
    "4. Install with compose": ["not as root", "keep-id", "podman-restart.service"],
    "9. Install with Quadlet": ["EnvironmentFile=", "%h"],
    "10. Third-party components": [
        "THIRD_PARTY_LICENSES_SERVER.md",
        "/usr/share/doc/hail/",
        "/console/licenses.txt",
        "scripts/gen-third-party-licenses.py",
    ],
}
CONSOLE_FEATURE = "--features console-embed"
CONSOLE_INSTALL = "pnpm install --frozen-lockfile"
CONSOLE_BUILD = "pnpm --filter @hail/console build"
CONSOLE_DIST = "COPY --from=console /src/console/dist ./console/dist"
LICENSES_FILE = "THIRD_PARTY_LICENSES_SERVER.md"
LICENSES_IN_BUNDLE = f"COPY {LICENSES_FILE} ./console/dist/licenses.txt"
LICENSES_IN_IMAGE = f"COPY --chown=0:0 --chmod=0444 LICENSE {LICENSES_FILE} /usr/share/doc/hail/"
PLAIN_REFERENCE = re.compile(r"\$\{[A-Z_]+\}")
BARE_ASSIGNMENT = re.compile(r"^[A-Z][A-Z0-9_]*=\S*$")


def secret_env_problems(where, names):
    return [
        f"{where}: {name} carries a secret in the environment; use a *_FILE setting"
        for name in names
        if SECRET_NAME.search(name) and not FILE_SETTING.search(name)
    ]


DEFAULTED = re.compile(r"\$\{[A-Z_]+:-([^}]*)\}")
LOOPBACK = ("127.0.0.1",)


def host_ip_bound(spec):
    parts = DEFAULTED.sub(r"\1", str(spec)).split(":", 1)
    return len(parts) == 2 and parts[0] in LOOPBACK


def trusted_proxies_problems(where, value):
    resolved = PLAIN_REFERENCE.sub("", DEFAULTED.sub(r"\1", str(value))).strip()
    if resolved:
        return [f"{where}: trusted proxies must be empty unless the operator sets them, found {resolved}"]
    return []


def is_bind_mount(spec):
    if isinstance(spec, dict):
        return spec.get("type") == "bind"
    return str(spec).split(":", 1)[0].startswith(("/", ".", "~", "$"))


def check_service_hardening(name, service):
    problems = []
    capabilities = set(service.get("cap_add") or [])
    allowed = POSTGRES_CAPS if name == "postgres" else set()
    if capabilities - allowed:
        problems.append(f"compose {name}: cap_add {sorted(capabilities - allowed)} is not allowed")
    for spec in service.get("volumes") or []:
        if is_bind_mount(spec):
            problems.append(f"compose {name}: volume {spec} is a bind mount; use a named volume")
    dependencies = service.get("depends_on") or {}
    if isinstance(dependencies, list):
        problems.append(f"compose {name}: depends_on must use the mapping form with a condition")
        dependencies = {}
    for dependency, options in dependencies.items():
        if not isinstance(options, dict) or options.get("condition") != "service_healthy":
            problems.append(f"compose {name}: depends_on {dependency} must wait for service_healthy")
    if service.get("read_only") is not True:
        problems.append(f"compose {name}: read_only must be true")
    if "ALL" not in service.get("cap_drop", []):
        problems.append(f"compose {name}: cap_drop must contain ALL")
    if "no-new-privileges:true" not in service.get("security_opt", []):
        problems.append(f"compose {name}: security_opt must contain no-new-privileges:true")
    if service.get("privileged"):
        problems.append(f"compose {name}: must not be privileged")
    if str(service.get("user", "")).split(":")[0] in ("0", "root"):
        problems.append(f"compose {name}: must not run as root")
    if service.get("network_mode"):
        problems.append(f"compose {name}: network_mode is not allowed")
    return problems


def secret_consumer_problems(where, name, service):
    return [
        f"{where}: secret {secret} must not be given to {name}"
        for secret in service.get("secrets", [])
        if name not in SECRET_CONSUMERS.get(secret, set())
    ]


def check_compose(path):
    problems = []
    document = yaml.safe_load(path.read_text())
    services = document["services"]
    for name, service in services.items():
        problems += check_service_hardening(name, service)
        environment = service.get("environment", {})
        problems += secret_env_problems(f"compose {name}", environment)
        if "HAIL_SERVER_TRUSTED_PROXIES" in environment:
            problems += trusted_proxies_problems(
                f"compose {name}", environment["HAIL_SERVER_TRUSTED_PROXIES"]
            )
        problems += secret_consumer_problems(f"compose {name}", name, service)
        for secret in service.get("secrets", []):
            if secret not in document["secrets"]:
                problems.append(f"compose {name}: secret {secret} is not defined")
        for spec in service.get("ports", []):
            if not host_ip_bound(spec):
                problems.append(f"compose {name}: port {spec} must be bound to a loopback address")
            if str(spec).endswith(":9090"):
                problems.append(f"compose {name}: the metrics port must not be published")
        if service.get("secrets") and not str(service.get("userns_mode", "")).startswith(
            f"keep-id:uid={SERVER_UID}"
        ) and name != "postgres":
            problems.append(f"compose {name}: secret files need userns_mode keep-id:uid={SERVER_UID}")
    grace = str(services["server"].get("stop_grace_period", "0s"))
    if not grace.endswith("s") or int(grace[:-1]) < MIN_STOP_SECS:
        problems.append(f"compose server: stop_grace_period must be at least {MIN_STOP_SECS}s")
    postgres = services["postgres"]
    if "ports" in postgres:
        problems.append("compose postgres: must not publish ports")
    if not DIGEST.search(postgres["image"]):
        problems.append("compose postgres: image must be pinned by digest")
    if postgres.get("networks") != ["backend"]:
        problems.append("compose postgres: must be on the backend network only")
    if "backend" not in services["server"].get("networks", []):
        problems.append("compose server: must be on the backend network to reach postgres")
    for name, network in document["networks"].items():
        if (network or {}).get("driver", "bridge") != "bridge":
            problems.append(f"compose network {name}: only the bridge driver is allowed")
    if document["networks"]["backend"].get("internal") is not True:
        problems.append("compose: the backend network must be internal")
    for name, secret in document["secrets"].items():
        if "file" not in secret:
            problems.append(f"compose secret {name}: must come from a file")
    return problems


def parse_unit(path):
    entries = []
    section = None
    for number, line in enumerate(path.read_text().splitlines(), 1):
        stripped = line.strip()
        if not stripped:
            continue
        if stripped.startswith(("#", ";")):
            entries.append((section, "comment", str(number)))
        elif stripped.startswith("["):
            section = stripped.strip("[]")
        else:
            key, _, value = stripped.partition("=")
            entries.append((section, key, value))
    return entries


def image_user(path):
    user = "root"
    for line in path.read_text().splitlines():
        stripped = line.strip()
        if stripped.startswith("FROM "):
            user = "root"
        elif stripped.startswith("USER "):
            user = stripped.split(None, 1)[1]
    return user


def runs_as_root(name, users):
    if not users:
        users = [image_user(QUADLET_IMAGE_FILES[name])] if name in QUADLET_IMAGE_FILES else ["root"]
    return any(user.split(":")[0] in ROOT_USERS for user in users)


def check_container_unit(path):
    name = path.name
    problems = []
    entries = parse_unit(path)
    values = {}
    for section, key, value in entries:
        values.setdefault((section, key), []).append(value)
        if key == "comment":
            problems.append(f"{name}: comments are not allowed (line {value})")
    container = lambda key: values.get(("Container", key), [])
    if set(container("AddCapability")) - (POSTGRES_CAPS if "postgres" in name else set()):
        problems.append(f"{name}: AddCapability {container('AddCapability')} is not allowed")
    as_root = runs_as_root(name, container("User"))
    if as_root and name not in QUADLET_ROOT_EXCEPTIONS:
        problems.append(f"{name}: must not run as root")
    if not as_root and name in QUADLET_ROOT_EXCEPTIONS:
        problems.append(f"{name}: does not run as root; remove it from QUADLET_ROOT_EXCEPTIONS")
    tmpfs = set(container("Tmpfs"))
    for target in sorted(QUADLET_READ_ONLY_TMPFS.get(name, set())):
        if f"{target}:ro" not in tmpfs:
            problems.append(f"{name}: Tmpfs={target}:ro is required; the image declares a volume there that ReadOnly=true leaves writable")
    if container("PodmanArgs"):
        problems.append(f"{name}: PodmanArgs can undo the hardening and is not allowed")
    for volume in container("Volume"):
        if not volume.split(":", 1)[0].endswith(".volume"):
            problems.append(f"{name}: Volume={volume} must be a named Quadlet volume, not a host path")
    if name not in QUADLET_NETWORKS or set(container("Network")) != QUADLET_NETWORKS[name]:
        problems.append(f"{name}: Network must be exactly {sorted(QUADLET_NETWORKS.get(name, []))}")
    secret_names = {secret.split(",")[0] for secret in container("Secret")}
    if name not in QUADLET_SECRETS or secret_names - QUADLET_SECRETS[name]:
        problems.append(f"{name}: Secret may only name {sorted(QUADLET_SECRETS.get(name, []))}")
    if name == "hail-server.container":
        for key in ("Requires", "After"):
            if "hail-postgres.service" not in values.get(("Unit", key), []):
                problems.append(f"{name}: {key}=hail-postgres.service is required")
    if container("ReadOnly") != ["true"]:
        problems.append(f"{name}: ReadOnly=true is required")
    if container("NoNewPrivileges") != ["true"]:
        problems.append(f"{name}: NoNewPrivileges=true is required")
    if "ALL" not in container("DropCapability"):
        problems.append(f"{name}: DropCapability=ALL is required")
    for secret in container("Secret"):
        options = dict(
            part.split("=", 1) for part in secret.split(",")[1:] if "=" in part
        )
        if options.get("type") != "mount" or options.get("mode") != "0400":
            problems.append(f"{name}: Secret={secret} must be a mount with mode=0400")
    problems += secret_env_problems(
        name, [value.split("=", 1)[0] for value in container("Environment")]
    )
    if name == "hail-server.container":
        stop = container("StopTimeout")
        if not stop or int(stop[0]) < MIN_STOP_SECS:
            problems.append(f"{name}: StopTimeout must be at least {MIN_STOP_SECS}")
    for spec in container("PublishPort"):
        if not host_ip_bound(spec):
            problems.append(f"{name}: PublishPort={spec} must be bound to a loopback address")
        if spec.endswith(":9090"):
            problems.append(f"{name}: the metrics port must not be published")
    if "postgres" in name and (container("PublishPort") or not DIGEST.search(container("Image")[0])):
        problems.append(f"{name}: no published ports and an image pinned by digest are required")
    return problems


def check_network_unit(path):
    entries = parse_unit(path)
    problems = [f"{path.name}: comments are not allowed" for _, key, _ in entries if key == "comment"]
    if path.name == "hail-backend.network" and ("Network", "Internal", "true") not in entries:
        problems.append(f"{path.name}: Internal=true is required")
    for section, key, value in entries:
        if section == "Network" and key == "Driver" and value != "bridge":
            problems.append(f"{path.name}: only the bridge driver is allowed")
    return problems


def check_env_example(path):
    problems = []
    for number, line in enumerate(path.read_text().splitlines(), 1):
        key, _, value = line.partition("=")
        if line.startswith("#"):
            problems.append(f"{path.name}: comments are not allowed (line {number})")
        if key.endswith("TRUSTED_PROXIES") and value.strip():
            problems.append(f"{path.name}: {key} must be empty in the example")
        if path.name in SECRETLESS_ENV_EXAMPLES and SECRET_LOOKING_KEY.search(key):
            problems.append(f"{path.name}: {key} looks like a secret; the edge reads every secret from a file in /run/secrets")
        if path.name in SECRETLESS_ENV_EXAMPLES and CREDENTIALS_IN_URL.search(value):
            problems.append(f"{path.name}: {key} carries credentials in a URL; the password belongs in the pgpass secret")
    return problems


def check_guide(path):
    problems = []
    sections = {}
    heading = None
    block = None
    for number, line in enumerate(path.read_text().splitlines(), 1):
        if line.startswith("## "):
            heading = line[3:].strip()
            sections[heading] = []
        if heading:
            sections[heading].append(line)
        if line.startswith("```"):
            block = None if block is not None else []
            continue
        if block is None:
            continue
        if any(BARE_ASSIGNMENT.match(earlier) for earlier in block) and re.match(r"(podman|\./|deploy/)", line):
            problems.append(f"{path.name}: line {number} runs a command after a bare assignment that the command does not see")
        block.append(line)
    for heading, phrases in GUIDE_PHRASES.items():
        body = "\n".join(sections.get(heading, []))
        problems += [
            f"{path.name}: section {heading} must mention {phrase}"
            for phrase in phrases
            if phrase not in body
        ]
    return problems


def check_rotation(path):
    document = yaml.safe_load(path.read_text())
    problems = []
    for name, service in document["services"].items():
        problems += secret_env_problems(f"rotation {name}", service.get("environment", {}))
        problems += secret_consumer_problems(f"rotation {name}", name, service)
    for name, secret in document["secrets"].items():
        if "file" not in secret:
            problems.append(f"rotation secret {name}: must come from a file")
    return problems


def check_containerfile(path):
    problems = []
    lines = [line.strip() for line in path.read_text().splitlines()]
    for number, line in enumerate(lines, 1):
        if line.startswith("#"):
            problems.append(f"{path.name}: comments are not allowed (line {number})")
        if line.startswith("FROM ") and not re.search(r"@sha256:[0-9a-f]{64}(\s|$)", line):
            problems.append(f"{path.name}: line {number} must pin its base image by digest")
    runs = [line for line in lines if line.startswith("RUN ")]
    if not any(CONSOLE_INSTALL in line for line in runs):
        problems.append(f"{path.name}: the console stage must run {CONSOLE_INSTALL}")
    if not any(CONSOLE_BUILD in line for line in runs):
        problems.append(f"{path.name}: the console stage must run {CONSOLE_BUILD}")
    if CONSOLE_DIST not in lines:
        problems.append(f"{path.name}: the build stage must copy the console bundle")
    if not any(line.startswith("RUN cargo build") and CONSOLE_FEATURE in line for line in runs):
        problems.append(f"{path.name}: the server must be built with {CONSOLE_FEATURE}")
    if lines.count(LICENSES_IN_BUNDLE) != 1 or lines.index(LICENSES_IN_BUNDLE) < lines.index(CONSOLE_DIST):
        problems.append(f"{path.name}: the build stage must copy the licence texts into the bundle after it: {LICENSES_IN_BUNDLE}")
    if lines.count(LICENSES_IN_IMAGE) != 1:
        problems.append(f"{path.name}: the image must carry the licence texts: {LICENSES_IN_IMAGE}")
    elif lines.index(LICENSES_IN_IMAGE) < max(index for index, line in enumerate(lines) if line.startswith("FROM ")):
        problems.append(f"{path.name}: the licence texts must be copied into the final stage")
    if not (ROOT / LICENSES_FILE).is_file():
        problems.append(f"{LICENSES_FILE} is missing; run scripts/gen-third-party-licenses.py")
    return problems


def main():
    problems = check_compose(DEPLOY / "compose.yaml")
    problems += check_containerfile(DEPLOY / "Containerfile.server")
    for unit in sorted((DEPLOY / "quadlet").rglob("*.container")):
        problems += check_container_unit(unit)
    for unit in sorted((DEPLOY / "quadlet").glob("*.network")):
        problems += check_network_unit(unit)
    problems += check_rotation(DEPLOY / "compose.rotation.yaml")
    problems += check_env_example(DEPLOY / "env.example")
    problems += check_env_example(DEPLOY / "quadlet" / "server.env.example")
    problems += check_env_example(DEPLOY / "quadlet" / "sip-edge" / "sip-edge.env.example")
    problems += check_guide(ROOT / "docs" / "DEPLOYMENT.md")
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        sys.exit(1)
    for name, reason in sorted(QUADLET_ROOT_EXCEPTIONS.items()):
        print(f"{name} runs as root by exception: {reason}")
    print("deploy files satisfy the hardening rules")


main()
