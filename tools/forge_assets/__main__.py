"""Stage local artwork for Forge. No remote calls or project-supplied commands."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys
import wave

from . import adapters, klein
from .project import ident, output_name


def parser():
    root = argparse.ArgumentParser(description=__doc__)
    commands = root.add_subparsers(required=True)
    listing = commands.add_parser("workflows", help="Read local ComfyUI graph metadata")
    listing.add_argument("--root", type=Path, required=True, help="ComfyUI user workflow directory")
    listing.add_argument("--limit", type=int, default=100)
    listing.set_defaults(handler=adapters.workflows)

    def command(key, note, handler):
        cmd = commands.add_parser(key, help=note)
        cmd.add_argument("--project", type=Path, required=True, help="Existing project directory")
        cmd.add_argument("--plugin", required=True, help="Data owner ID")
        cmd.add_argument("--id", required=True, help="Stable recipe ID")
        cmd.add_argument("--input", type=Path, required=True)
        cmd.add_argument("--output", required=True, help="A single output filename")
        cmd.add_argument("--depends", action="append", help="Recipe ID (repeatable)")
        cmd.add_argument("--meta", type=Path, help="Additional recipe metadata JSON")
        cmd.add_argument("--replace", help="Current manifest SHA-256 to replace an existing recipe")
        cmd.set_defaults(handler=handler)
        return cmd

    command("import", "Import a supported local visual asset", adapters.imported)
    blender = command("blender", "Export a trusted rigid .blend as GLB", adapters.blender)
    blender.add_argument("--blender", type=Path, required=True, help="Local Blender executable")
    blender.add_argument("--body", help="Rename one object to body in memory only")
    blender.add_argument("--timeout", type=int, default=900)
    fx = command("oreofx", "Import a render or run an explicit headless FX job", adapters.oreofx)
    fx.add_argument("--oreofx", type=Path, help="Local OreoFX-MCP executable, for JSON inputs")
    fx.add_argument("--palette", type=Path, help="Matching PAL for an existing SHP")
    fx.add_argument("--allow-clipped", action="store_true", help="Accept frames touching the canvas")
    fx.add_argument("--timeout", type=int, default=1800)
    comfy = command("comfy", "Register a saved ComfyUI result for DDS production", adapters.comfy)
    comfy.add_argument("--workflow", type=Path, required=True, help="Editor or API graph JSON")
    tile = command("klein", "Render one fixed tiling graph via local ComfyUI", klein.execute)
    tile.add_argument("--port", type=int, required=True, help="Local 127.0.0.1 ComfyUI port")
    tile.add_argument("--timeout", type=int, default=900)
    wav = command("sonniss", "Import a WAV relative to a selected local library", adapters.sonniss)
    wav.add_argument("--library", type=Path, required=True)
    wav.add_argument("--pcm16", action="store_true", help="Convert 24/32-bit integer PCM to 16-bit")
    return root


def main():
    args = parser().parse_args()
    try:
        if not 1 <= getattr(args, "limit", 1) <= 500:
            raise ValueError("Expected --limit 1..500")
        if not 1 <= getattr(args, "timeout", 1) <= 86400:
            raise ValueError("Expected --timeout 1..86400 seconds")
        if hasattr(args, "project"):
            ident(args.id)
            ident(args.plugin)
            output_name(args.output)
        report = args.handler(args)
    except (ValueError, OSError, TypeError, KeyError, EOFError, RecursionError, wave.Error,
            subprocess.TimeoutExpired) as exc:
        print(json.dumps(dict(ok=False, error=str(exc)), ensure_ascii=False), file=sys.stderr)
        return 1
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
