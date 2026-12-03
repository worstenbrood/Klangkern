"""Discover operator-installed VST3 bundles and provision isolated workers."""

from dataclasses import dataclass
import hashlib
import importlib.util
import json
import math
import os
from pathlib import Path
import re
import shutil
from struct import Struct
import subprocess
import tempfile
import time


WRAPPER = Path(__file__).with_name("probe-vst3.sh")
WINDOWS_WRAPPER = WRAPPER.parent / "experiments" / "run-windows-vst-worker.sh"
DEFAULT_VST3_DIRECTORY = "vst3"
MAXIMUM_PLUGINS = 8
INSTANCES_PER_PLUGIN = 2
MAXIMUM_BUNDLES = 32
MAXIMUM_PARAMETERS = 32
MAXIMUM_CATALOG_BYTES = 128 * 1024
FRAME_HEADER = Struct(">I")
SCAN_BUDGET_SECONDS = 12
SCAN_TIMEOUT_SECONDS = 3
MAXIMUM_WINDOWS_PLUGINS = 2
WINDOWS_SCAN_BUDGET_SECONDS = 35
WINDOWS_SCAN_TIMEOUT_SECONDS = 25
WINDOWS_PAGE_SIZE = 4096
CONTINUOUS_STEP = 0.001
FIRST_HASHED_KIND = 4


@dataclass(frozen=True)
class Vst3Scan:
    worker: str | None
    directory: str | None
    bundle: str | None = None
    revision: str | None = None

    @property
    def folder(self):
        return str(Path(self.bundle).parent) if self.bundle else self.directory


def scan_source(configuration, args, settings_directory):
    selection = configuration.get("vst3") if configuration is not None else None
    if isinstance(selection, dict):
        directory, revision = selection.get("directory"), selection.get("revision")
        if (isinstance(directory, str) and not any(ord(character) < 32 for character in directory)
                and Path(directory).is_absolute() and Path(directory).anchor != directory):
            return Vst3Scan(args.vst3_worker, directory, revision=revision if isinstance(revision, str) else None)
    if args.vst3_bundle:
        return Vst3Scan(args.vst3_worker, None, bundle=args.vst3_bundle)
    return Vst3Scan(args.vst3_worker, args.vst3_dir or str(settings_directory / DEFAULT_VST3_DIRECTORY))


def kind_for(class_id):
    digest = hashlib.sha256(class_id.encode("ascii")).digest()
    return FIRST_HASHED_KIND + int.from_bytes(digest[:4], "big") % ((1 << 31) - FIRST_HASHED_KIND)


def quoted(value):
    cleaned = "".join(character for character in value if character.isprintable())[:128]
    return json.dumps(cleaned, ensure_ascii=False)


def bundles(root, single, deadline):
    if single:
        yield Path(single)
        return
    for folder, directories, _ in os.walk(root, followlinks=False):
        if time.monotonic() >= deadline:
            return
        directories.sort()
        for name in tuple(directories):
            candidate = Path(folder) / name
            if candidate.is_symlink() or name.endswith(".vst3"):
                directories.remove(name)
                if name.endswith(".vst3") and not candidate.is_symlink():
                    yield candidate


def load_worker_schema(worker):
    binding = Path(worker).with_name("vst3_worker_pb2.py")
    spec = importlib.util.spec_from_file_location("vst3_worker_pb2", binding)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def catalog_messages(data, schema):
    from google.protobuf.message import DecodeError

    offset = 0
    while offset < len(data):
        if len(data) - offset < FRAME_HEADER.size:
            raise ValueError("Truncated VST3 catalog frame header")
        size = FRAME_HEADER.unpack_from(data, offset)[0]
        offset += FRAME_HEADER.size
        if not 0 < size <= len(data) - offset:
            raise ValueError("Invalid VST3 catalog frame size")
        try:
            reply = schema.Reply.FromString(data[offset:offset + size])
        except DecodeError as error:
            raise ValueError("Invalid VST3 catalog message") from error
        offset += size
        if not reply.HasField("plugin"):
            raise ValueError("Expected VST3 plugin metadata")
        yield reply.plugin


def descriptors(wrap, bundle, environment, log, timeout, schema):
    with tempfile.TemporaryFile() as output:
        try:
            result = subprocess.run([*wrap, str(bundle), "--scan"], env=environment,
                                    stdout=output, stderr=log, timeout=timeout, check=False)
            output.seek(0)
            data = output.read(MAXIMUM_CATALOG_BYTES + 1)
            if result.returncode or len(data) > MAXIMUM_CATALOG_BYTES:
                return
        except (OSError, subprocess.SubprocessError) as error:
            print(f"VST3 scan skipped {bundle.name}: {error}", file=log, flush=True)
            return
    try:
        plugins = list(catalog_messages(data, schema))
    except ValueError as error:
        print(f"VST3 scan skipped {bundle.name}: {error}", file=log, flush=True)
        return
    for plugin in plugins:
        try:
            class_id = plugin.class_id.upper()
            parameters = plugin.parameters
            if not re.fullmatch(r"[0-9A-F]{32}", class_id):
                continue
            if len(parameters) > MAXIMUM_PARAMETERS:
                continue
            inputs, outputs = plugin.inputs, plugin.outputs
            if len(inputs) != 1 or len(outputs) != 1:
                print(f"VST3 rack skipped {plugin.name}: requires one input and one output audio bus", file=log, flush=True)
                continue
            input_bus, output_bus = inputs[0], outputs[0]
            if any(bus.channels not in (1, 2) for bus in (input_bus, output_bus)):
                continue
            fields = [quoted(class_id), quoted(plugin.name),
                      quoted(input_bus.name), str(input_bus.channels),
                      quoted(output_bus.name), str(output_bus.channels), str(len(parameters))]
            for parameter in parameters:
                default = parameter.default_normalized
                steps = parameter.steps
                if not math.isfinite(default) or not 0 <= default <= 1 or steps < 0:
                    raise ValueError("Invalid VST3 parameter range")
                bypass = parameter.host_bypass and steps == 1
                unit = parameter.unit if parameter.minimum == 0 and parameter.maximum == 1 else ""
                fields.extend((quoted(str(parameter.id)), quoted(parameter.name), quoted(f" {unit}" if unit else ""),
                               str(default), str(1 / steps if steps else CONTINUOUS_STEP), str(int(bypass))))
            yield class_id, kind_for(class_id), fields
        except (KeyError, TypeError, ValueError, AttributeError, OverflowError):
            continue


def start_workers(scan, environment, log, sample_rate, workers):
    sandbox = environment.get("KLANGKERN_BWRAP") or "bwrap"
    if not shutil.which(sandbox, path=environment.get("PATH")):
        return (), {}, "Bubblewrap is unavailable. Check the launcher configuration."
    try:
        schema = load_worker_schema(scan.worker)
    except (ImportError, OSError, TypeError, RuntimeError) as error:
        print(f"VST3 worker schema unavailable: {error}", file=log, flush=True)
        return (), {}, "Install the VST3 worker's Protobuf bindings and Python runtime. See vst3.log."
    root = None
    if scan.directory:
        root = Path(scan.directory).resolve()
        if not root.is_dir() or root == root.parent:
            return (), {}, "The VST3 folder is unavailable on the Pi."
    kinds = set()
    lines = []
    worker_lines = []
    fds = []

    def scan_group(wrap, directory, single, budget, timeout, limit, windows=False):
        deadline = time.monotonic() + budget
        stop_at = len(kinds) + limit
        for index, bundle in enumerate(bundles(directory, single, deadline)):
            remaining = deadline - time.monotonic()
            if index >= MAXIMUM_BUNDLES or len(kinds) >= stop_at or remaining <= 0:
                break
            for class_id, kind, fields in descriptors(wrap, bundle, environment, log, min(timeout, remaining), schema):
                if len(kinds) >= stop_at:
                    break
                if kind in kinds:
                    continue
                kinds.add(kind)
                if windows:
                    fields[1] = quoted(f"{json.loads(fields[1])} (Windows)")
                lines.append(" ".join((str(kind), *fields)))
                for _ in range(INSTANCES_PER_PLUGIN):
                    try:
                        worker = subprocess.Popen([*wrap, str(bundle), class_id, "--stream", str(sample_rate)],
                                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, env=environment)
                    except OSError as error:
                        print(f"VST3 worker skipped {bundle.name}: {error}", file=log, flush=True)
                        break
                    workers.append(worker)
                    pipes = (worker.stdin.fileno(), worker.stdout.fileno())
                    fds.extend(pipes)
                    worker_lines.append(" ".join((str(kind), *map(str, pipes))))

    scan_group(["bash", str(WRAPPER), scan.worker], root, scan.bundle,
               SCAN_BUDGET_SECONDS, SCAN_TIMEOUT_SECONDS, MAXIMUM_PLUGINS)
    if windows_folder := environment.get("KLANGKERN_WINDOWS_VST_DIRECTORY"):
        directory = Path(windows_folder).resolve()
        if os.sysconf("SC_PAGE_SIZE") != WINDOWS_PAGE_SIZE:
            print("Windows VST3 scan skipped: requires a 4 KiB kernel.", file=log, flush=True)
        elif not directory.is_dir() or directory == directory.parent:
            print("Windows VST3 scan skipped: invalid plugin directory.", file=log, flush=True)
        else:
            scan_group(["bash", str(WINDOWS_WRAPPER)], directory, None, WINDOWS_SCAN_BUDGET_SECONDS,
                       WINDOWS_SCAN_TIMEOUT_SECONDS, MAXIMUM_WINDOWS_PLUGINS, windows=True)
    error = None if fds else "No compatible VST3 plugins could be loaded. See vst3.log."
    return fds, {"KLANGKERN_VST3_CATALOG": "\n".join(lines), "KLANGKERN_VST3_WORKERS": "\n".join(worker_lines)}, error
