"""Explicit CLI only. Submit one bounded, fixed graph to local ComfyUI.

Neither a Forge RPC nor a project recipe can submit work, choose an address
or select executable nodes. Saved Comfy workflows are handled by 'comfy'.
"""
from __future__ import annotations

from http.client import HTTPConnection, HTTPException
import json
import re
import struct
import time
from urllib.parse import urlencode
from uuid import uuid4

from .project import encode, extension, local, read, register, require, sha, unique


def recipe(data):
    r = json.loads(data.decode("utf-8-sig"), object_pairs_hook=unique)
    require(isinstance(r, dict) and set(r) == {"version", "text", "size", "seed"}
            and type(r["version"]) is int and r["version"] == 1, "Expected version, text, size, seed")
    require(type(r["size"]) is int and r["size"] in (512, 768, 1024), "Expected a 512, 768 or 1024 tile")
    require(type(r["seed"]) is int and 0 <= r["seed"] < 2**53, "Invalid noise seed")
    text = r["text"]
    require(isinstance(text, str) and 3 <= len(text.strip()) <= 2048 and "\x00" not in text, "Invalid prompt")
    text.encode("utf8")
    return r


def graph(r, prefix):
    def node(name, **values):
        return {"class_type": name, "inputs": values}
    size = r["size"]
    return {
        "1": node("UNETLoader", unet_name="flux-2-klein-4b-fp8.safetensors", weight_dtype="default"),
        "2": node("CLIPLoader", clip_name="qwen_3_4b.safetensors", type="flux2", device="default"),
        "3": node("VAELoader", vae_name="flux2-vae.safetensors"),
        "4": node("AdvancedTilingSettings", mode="Rectangular", rotation=0.0),
        "5": node("AdvancedTiling", model=["1", 0], settings=["4", 0]),
        "6": node("CLIPTextEncode", text=r["text"], clip=["2", 0]),
        "7": node("ConditioningZeroOut", conditioning=["6", 0]),
        "8": node("CFGGuider", model=["5", 0], positive=["6", 0], negative=["7", 0], cfg=1.0),
        "9": node("RandomNoise", noise_seed=r["seed"]),
        "10": node("KSamplerSelect", sampler_name="euler"),
        "11": node("Flux2Scheduler", steps=4, width=size, height=size),
        "12": node("EmptyFlux2LatentImage", width=size, height=size, batch_size=1),
        "13": node("SamplerCustomAdvanced", noise=["9", 0], guider=["8", 0], sampler=["10", 0],
                   sigmas=["11", 0], latent_image=["12", 0]),
        "14": node("AdvancedTilingVAEDecode", settings=["4", 0], samples=["13", 0], vae=["3", 0], crop=False),
        "15": node("SaveImage", images=["14", 0], filename_prefix=prefix),
    }


def local_client(port, timeout):
    require(type(port) is int and 1024 <= port <= 65535, "Specify a local ComfyUI port in 1024..65535")
    deadline = time.monotonic() + timeout

    def request(path, payload=None, *, image=False):
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("ComfyUI deadline reached. No shared queue was cancelled.")
        conn = HTTPConnection("127.0.0.1", port, timeout=min(30, remaining))
        try:
            if payload is None:
                conn.request("GET", path)
            else:
                conn.request("POST", path, encode(payload), {"Content-Type": "application/json"})
            result = conn.getresponse()
            cap = (8 if image else 2) << 20
            raw = result.read(cap + 1)
            require(len(raw) <= cap, "Oversized ComfyUI response")
            if result.status != 200:
                raise ValueError(f"ComfyUI HTTP {result.status} {raw[:500].decode('utf8', errors='replace')}")
            if image:
                require(result.getheader("Content-Type", "").split(";")[0] == "image/png", "Expected PNG")
                return raw
            doc = json.loads(raw)
            require(isinstance(doc, dict), "Expected ComfyUI JSON response")
            return doc
        except HTTPException as exc:
            raise ValueError(f"ComfyUI connection failed: {exc}") from exc
        finally:
            conn.close()

    return request


def generate(request, spec):
    status = request("/prompt")
    require(isinstance(status.get("exec_info"), dict) and status["exec_info"].get("queue_remaining") == 0,
            "Local queue busy or unavailable, try again when idle")
    token = uuid4().hex
    prefix = "OreoForge_" + token
    prompt = graph(spec, prefix)
    receipt = request("/prompt", dict(prompt=prompt, client_id=token))
    key = receipt.get("prompt_id", "")
    require(isinstance(key, str) and re.fullmatch("[a-f0-9-]{32,36}", key)
            and not receipt.get("node_errors"), "ComfyUI did not acknowledge the graph")
    while True:
        history = request("/history/" + key)
        if key in history:
            row = history[key]
            require(isinstance(row, dict) and isinstance(row.get("status"), dict)
                    and row["status"].get("completed") is True
                    and row["status"].get("status_str") == "success",
                    f"ComfyUI job {key} failed, inspect the local log")
            break
        time.sleep(0.4)
    require(isinstance(row.get("outputs"), dict) and isinstance(row["outputs"].get("15"), dict),
            "Missing graph output")
    images = row["outputs"]["15"].get("images", [])
    require(isinstance(images, list) and len(images) == 1 and isinstance(images[0], dict),
            "Expected one image from the requested SaveImage node")
    image = images[0]
    name = image.get("filename")
    require(isinstance(name, str) and re.fullmatch(prefix + r"_[0-9]+_?\.png", name)
            and image.get("type") == "output" and image.get("subfolder") == "",
            "Result is not from this job")
    data = request("/view?" + urlencode(dict(filename=name, type="output")), image=True)
    side = spec["size"]
    require(data.startswith(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR") and
            data[16:24] == struct.pack(">II", side, side), "Returned PNG does not match requested dimensions")
    return data, dict(tool="comfyui", mode="klein", job=key, input=spec,
                      graphSha256=sha(encode(graph(spec, "OreoForge"))), imageSha256=sha(data))


def execute(args):
    require(extension(args.output) == "dds", "Klein tiles require a DDS destination")
    local(args.project)
    spec = recipe(read(local(args.input), 16 << 10))
    data, origin = generate(local_client(args.port, args.timeout), spec)
    return register(args, "png", data, origin, defaults={"size": [spec["size"], spec["size"]]})
