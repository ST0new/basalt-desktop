#!/usr/bin/env python3
"""Measure the four fixtures used by Basalt's own browser Benchmark.

The script only talks to a running local Basalt server. It does not restart the
service or modify its configuration. Results exclude response bodies and keep
the server-reported timings plus a compact hardware snapshot.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import statistics
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path
from typing import Any


ORDER = ("conv", "struct", "prose", "prefill")
PROMPTS = {
    "conv": (
        "Explain how a B-tree differs from an LSM tree, with a worked example "
        "of each. About 600 words."
    ),
    "struct": (
        'Output a JSON array of 200 objects, no prose, no fence. Keys in order: '
        '"id" (1..200), "name" ("item_"+id), "category" (cycle '
        'alpha,beta,gamma,delta), "value" (id*7), "active" (true if id even), '
        '"tags" (["t1","t2"]). Start with [ end with ].'
    ),
    "prose": "Write an essay on the Odyssey.",
}
PARAMS = {"conv": (1200, 0.6), "struct": (8192, 0.0), "prose": (1200, 0.6)}
FILLER_CHARS = 32700


def imul(left: int, right: int) -> int:
    return ((left & 0xFFFFFFFF) * (right & 0xFFFFFFFF)) & 0xFFFFFFFF


def filler(chars: int = FILLER_CHARS) -> str:
    """Reproduce bench.js benchFiller(), including its 32-bit PRNG."""
    state = 20260910

    def rnd() -> float:
        nonlocal state
        state = (state + 0x6D2B79F5) & 0xFFFFFFFF
        value = imul(state ^ (state >> 15), 1 | state)
        value = ((value + imul(value ^ (value >> 7), 61 | value)) & 0xFFFFFFFF) ^ value
        value &= 0xFFFFFFFF
        return ((value ^ (value >> 14)) & 0xFFFFFFFF) / 4294967296

    def pick(items: list[str]) -> str:
        return items[int(rnd() * len(items))]

    syllables = [
        "ba", "ko", "ne", "tri", "su", "mx", "dh", "ra", "qu", "li", "vo",
        "ze", "pro", "net", "sync", "dat", "mon", "gw", "ssl", "rpc", "ftp",
        "smt", "ldap", "ntp", "x11",
    ]
    words = [
        "service", "gateway", "remote", "control", "protocol", "server", "agent",
        "daemon", "transfer", "session", "monitor", "relay", "name", "mail",
        "port", "bridge", "access", "message", "registry", "channel",
    ]
    out = ""
    while len(out) < chars:
        name = "".join(pick(syllables) for _ in range(3 + int(rnd() * 3)))
        port = 1 + int(rnd() * 65535)
        proto = "tcp" if rnd() < 0.5 else "udp"
        description = pick(words)
        if rnd() < 0.5:
            description += " " + pick(words)
        out += f"{name}\t\t{port}/{proto}\t\t# {description}\n"
    return out[:chars]


def payload(fixture: str, model: str, new_token_cap: int = 0) -> dict[str, Any]:
    if fixture == "prefill":
        messages = [{
            "role": "user",
            "content": f"Document {int(time.time() * 1000)}:\n" + filler()
            + "\n\nIn one sentence, what is this document?",
        }]
        max_tokens, temperature = 32, 0.0
    else:
        messages = [{"role": "user", "content": PROMPTS[fixture]}]
        max_tokens, temperature = PARAMS[fixture]
    if new_token_cap > 0 and fixture != "prefill":
        max_tokens = min(max_tokens, new_token_cap)
    return {
        "model": model,
        "messages": messages,
        "max_tokens": max_tokens,
        "temperature": temperature,
        "chat_template_kwargs": {"enable_thinking": False},
    }


def get_json(base: str, path: str, timeout: float = 10.0) -> Any:
    with urllib.request.urlopen(base + path, timeout=timeout) as response:
        return json.load(response)


def post_json(base: str, path: str, body: dict[str, Any], timeout: float) -> Any:
    request = urllib.request.Request(
        base + path,
        data=json.dumps(body).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return json.load(response)


def wait_idle(base: str, deadline_seconds: float) -> None:
    deadline = time.monotonic() + deadline_seconds
    while True:
        state = get_json(base, "/metrics")["live"]
        if (
            state.get("state") == "idle"
            and state.get("slots", {}).get("active", 0) == 0
            and not state.get("queued")
        ):
            return
        if time.monotonic() >= deadline:
            raise TimeoutError("Basalt is still busy; refusing to mix a benchmark with user traffic")
        time.sleep(2.0)


def compact_metrics(raw: dict[str, Any]) -> dict[str, Any]:
    engine = raw.get("engine", {})
    hardware = raw.get("hardware", {})
    gpu = (hardware.get("gpus") or [{}])[0]
    gap_counts = raw.get("gaps", {}).get("counts", {})
    return {
        "state": raw.get("live", {}).get("state"),
        "engine": {
            key: engine.get(key)
            for key in (
                "model", "max_context", "context", "kv", "kv_resident", "spec",
                "mtp_max", "lookup", "vram_free_mib", "ram_experts_mib",
                "expert_cache_mib", "expert_total", "pool_workers", "spill",
            )
        },
        "totals": raw.get("totals", {}),
        "gpu": {
            key: gpu.get(key)
            for key in ("index", "util", "mem_used", "mem_total", "temp", "power", "throttle")
        },
        "cpu_percent": hardware.get("cpu"),
        "ram_used": hardware.get("ram_used"),
        "ram_total": hardware.get("ram_total"),
        "disk_read_mb": hardware.get("disk_read_mb"),
        "gap_cpu_offload": gap_counts.get("cpu_offload"),
    }


def struct_diagnostics(text: str) -> dict[str, Any]:
    stripped = text.strip()
    result: dict[str, Any] = {
        "starts_array": stripped.startswith("["),
        "ends_array": stripped.endswith("]"),
    }
    try:
        parsed = json.loads(stripped)
        result["valid_json"] = True
        result["array_length"] = len(parsed) if isinstance(parsed, list) else None
        if isinstance(parsed, list):
            result["all_expected"] = parsed == [
                {
                    "id": index,
                    "name": f"item_{index}",
                    "category": ("alpha", "beta", "gamma", "delta")[(index - 1) % 4],
                    "value": index * 7,
                    "active": index % 2 == 0,
                    "tags": ["t1", "t2"],
                }
                for index in range(1, 201)
            ]
    except json.JSONDecodeError as error:
        result["valid_json"] = False
        result["json_error"] = error.msg
    return result


def run_fixture(
    base: str,
    fixture: str,
    model: str,
    timeout: float,
    new_token_cap: int = 0,
) -> dict[str, Any]:
    before = compact_metrics(get_json(base, "/metrics"))
    body = payload(fixture, model, new_token_cap)
    request_started = time.monotonic()
    response = post_json(base, "/v1/chat/completions", body, timeout)
    wall_seconds = time.monotonic() - request_started
    after = compact_metrics(get_json(base, "/metrics"))
    choice = (response.get("choices") or [{}])[0]
    message = choice.get("message") or {}
    text = message.get("content") or ""
    usage = response.get("usage") or {}
    timings = response.get("timings") or {}
    result = {
        "fixture": fixture,
        "wall_seconds": round(wall_seconds, 3),
        "finish_reason": choice.get("finish_reason"),
        "usage": usage,
        "timings": timings,
        "content_chars": len(text),
        "content_sha256": hashlib.sha256(text.encode("utf-8")).hexdigest(),
        "reasoning_chars": len(message.get("reasoning_content") or ""),
        "reasoning_budget_met": None,
        "metrics_before": before,
        "metrics_after": after,
    }
    if fixture == "struct":
        result["structure"] = struct_diagnostics(text)
    if fixture == "prefill":
        result["text_preview"] = text[:500]
    return result


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", default="http://127.0.0.1:8080")
    parser.add_argument("--label", required=True)
    parser.add_argument("--passes", type=int, default=1)
    parser.add_argument(
        "--fixtures",
        default=",".join(ORDER),
        help="comma-separated subset of conv,struct,prose,prefill (order is preserved)",
    )
    parser.add_argument(
        "--new-token-cap",
        type=int,
        default=0,
        help="cap requested new tokens for the generation fixtures; 0 keeps full fixture limits",
    )
    parser.add_argument("--timeout", type=float, default=300.0)
    parser.add_argument("--idle-wait", type=float, default=600.0)
    parser.add_argument("--output-dir", default=str(Path(__file__).parent / "results"))
    args = parser.parse_args()
    base = args.base.rstrip("/")
    requested = [item.strip() for item in args.fixtures.split(",") if item.strip()]
    unknown = [item for item in requested if item not in ORDER]
    if unknown:
        parser.error(f"unknown fixtures: {', '.join(unknown)}")
    fixtures = [item for item in ORDER if item in requested]
    if not fixtures:
        parser.error("at least one fixture is required")

    health = get_json(base, "/health")
    if not health.get("loaded") or health.get("loading"):
        print("The model is not ready; refusing to benchmark.", file=sys.stderr)
        return 2
    props = get_json(base, "/props")
    model = props.get("model_alias")
    if not model:
        print("No model alias reported by /props.", file=sys.stderr)
        return 2
    initial = compact_metrics(get_json(base, "/metrics"))
    report: dict[str, Any] = {
        "schema": 1,
        "label": args.label,
        "started_at": datetime.now(timezone.utc).astimezone().isoformat(timespec="seconds"),
        "base_url": base,
        "model": model,
        "build": props.get("build_info"),
        "default_generation_settings": props.get("default_generation_settings"),
        "fixtures": fixtures,
        "new_token_cap": args.new_token_cap,
        "initial_metrics": initial,
        "passes": [],
    }

    for index in range(args.passes):
        wait_idle(base, args.idle_wait)
        rows = {}
        for fixture in fixtures:
            print(f"[{args.label}] pass {index + 1}/{args.passes}: {fixture}", flush=True)
            row = run_fixture(base, fixture, model, args.timeout, args.new_token_cap)
            rows[fixture] = row
            timing_line = {key: row["timings"].get(key) for key in (
                "predicted_n", "predicted_per_second", "prompt_n",
                "prompt_per_second", "draft_n", "draft_n_accepted",
            )}
            print(json.dumps({
                "fixture": fixture,
                "wall_seconds": row["wall_seconds"],
                "timings": timing_line,
                "finish_reason": row["finish_reason"],
                **({"structure": row["structure"]} if "structure" in row else {}),
            }, ensure_ascii=False), flush=True)
        report["passes"].append({"index": index + 1, "fixtures": rows})

    report["finished_at"] = datetime.now(timezone.utc).astimezone().isoformat(timespec="seconds")
    destination = Path(args.output_dir)
    destination.mkdir(parents=True, exist_ok=True)
    stamp = datetime.now().strftime("%Y%m%d-%H%M%S")
    output = destination / f"{stamp}-{args.label}.json"
    output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"saved {output}", flush=True)

    for pass_result in report["passes"]:
        print(f"pass {pass_result['index']} summary:")
        for fixture, row in pass_result["fixtures"].items():
            timing = row["timings"]
            if fixture == "prefill":
                metric = timing.get("prompt_per_second")
                unit = "prompt tok/s"
            else:
                metric = timing.get("predicted_per_second")
                unit = "decode tok/s"
            print(f"  {fixture}: {metric} {unit}, {row['wall_seconds']} s wall")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
