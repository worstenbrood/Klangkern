"""Discover operator-installed Linux VST3 bundles and provision isolated workers."""

import hashlib
import json
import math
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time


WRAPPER = Path(__file__).with_name("probe-vst3.sh")
MAXIMUM_PLUGINS = 8
INSTANCES_PER_PLUGIN = 2
MAXIMUM_BUNDLES = 32
MAXIMUM_PARAMETERS = 32
MAXIMUM_CATALOG_BYTES = 128 * 1024
SCAN_BUDGET_SECONDS = 12
SCAN_TIMEOUT_SECONDS = 3
CONTINUOUS_STEP = 0.001
# Reserved numeric IDs are aliases for classes used by older saved racks and presets.
LEGACY_KINDS = {"0CDBB66985D548A9BFD8371909D24BB3": 3}


def kind_for(class_id):
    digest = hashlib.sha256(class_id.encode("ascii")).digest()
    return LEGACY_KINDS.get(class_id, 4 + int.from_bytes(digest[:4], "big") % ((1 << 31) - 4))


def quoted(value):
    cleaned = "".join(character for character in value if character.isprintable())[:128]
    return json.dumps(cleaned, ensure_ascii=False)


def bundles(root, single):
    if single:
        yield Path(single)
        return
    for folder, directories, _ in os.walk(root, followlinks=False):
        directories.sort()
        for name in tuple(directories):
            candidate = Path(folder) / name
            if candidate.is_symlink() or name.endswith(".vst3"):
                directories.remove(name)
                if name.endswith(".vst3") and not candidate.is_symlink():
                    yield candidate


def descriptors(wrap, bundle, environment, log, timeout):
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
    for line in data.splitlines():
        try:
            plugin = json.loads(line)
            class_id = plugin["id"].upper()
            parameters = plugin["parameters"]
            if not re.fullmatch(r"[0-9A-F]{32}", class_id) or not isinstance(parameters, list):
                continue
            if len(parameters) > MAXIMUM_PARAMETERS:
                continue
            inputs, outputs = plugin["inputs"], plugin["outputs"]
            if len(inputs) != 1 or len(outputs) != 1:
                print(f"VST3 rack skipped {plugin['name']}: requires one input and one output audio bus", file=log, flush=True)
                continue
            input_bus, output_bus = inputs[0], outputs[0]
            if any(type(bus["channels"]) is not int or bus["channels"] not in (1, 2)
                   for bus in (input_bus, output_bus)):
                continue
            fields = [quoted(class_id), quoted(plugin["name"]),
                      quoted(input_bus["name"]), str(input_bus["channels"]),
                      quoted(output_bus["name"]), str(output_bus["channels"]), str(len(parameters))]
            for parameter in parameters:
                default = parameter["defaultNormalized"]
                steps = parameter["steps"]
                if not math.isfinite(default) or not 0 <= default <= 1 or type(steps) is not int or steps < 0:
                    raise ValueError("Invalid VST3 parameter range")
                bypass = parameter["hostBypass"] is True
                unit = parameter["unit"] if parameter["min"] == 0 and parameter["max"] == 1 else ""
                fields.extend((quoted(str(parameter["id"])), quoted(parameter["name"]), quoted(f" {unit}" if unit else ""),
                               str(default), str(1 / steps if steps else CONTINUOUS_STEP), str(int(bypass))))
            yield class_id, kind_for(class_id), fields
        except (KeyError, TypeError, ValueError, AttributeError, OverflowError):
            continue


def start_workers(args, environment, log, sample_rate, workers):
    kinds = set()
    lines = []
    worker_lines = []
    fds = []
    wrap = ["bash", str(WRAPPER), args.vst3_worker]
    deadline = time.monotonic() + SCAN_BUDGET_SECONDS
    for index, bundle in enumerate(bundles(args.vst3_dir, args.vst3_bundle)):
        remaining = deadline - time.monotonic()
        if index >= MAXIMUM_BUNDLES or len(kinds) >= MAXIMUM_PLUGINS or remaining <= 0:
            break
        for class_id, kind, fields in descriptors(wrap, bundle, environment, log, min(SCAN_TIMEOUT_SECONDS, remaining)):
            if len(kinds) >= MAXIMUM_PLUGINS:
                break
            if kind in kinds:
                continue
            kinds.add(kind)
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
    return fds, {"KLANGKERN_VST3_CATALOG": "\n".join(lines), "KLANGKERN_VST3_WORKERS": "\n".join(worker_lines)}
