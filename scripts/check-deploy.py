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


def check_service_hardening(name, service):
    problems = []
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


def check_compose(path):
    problems = []
    document = yaml.safe_load(path.read_text())
    services = document["services"]
    for name, service in services.items():
        problems += check_service_hardening(name, service)
        environment = service.get("environment", {})
        problems += secret_env_problems(f"compose {name}", environment)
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
    return problems


def check_rotation(path):
    document = yaml.safe_load(path.read_text())
    problems = []
    for name, service in document["services"].items():
        problems += secret_env_problems(f"rotation {name}", service.get("environment", {}))
    for name, secret in document["secrets"].items():
        if "file" not in secret:
            problems.append(f"rotation secret {name}: must come from a file")
    return problems


def main():
    problems = check_compose(DEPLOY / "compose.yaml")
    for unit in sorted((DEPLOY / "quadlet").glob("*.container")):
        problems += check_container_unit(unit)
    for unit in sorted((DEPLOY / "quadlet").glob("*.network")):
        problems += check_network_unit(unit)
    problems += check_rotation(DEPLOY / "compose.rotation.yaml")
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        sys.exit(1)
    print("deploy files satisfy the hardening rules")


main()
