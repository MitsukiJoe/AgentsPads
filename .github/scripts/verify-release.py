"""Check the packaged files that will actually be distributed, before publishing."""

import hashlib
import json
import os
import plistlib
import re
import subprocess
import sys
import zipfile
from pathlib import Path

# Public certificate of the published Android app. Changing this requires a
# deliberate, compatible key rotation, never an implicit debug-key fallback.
ANDROID_SIGNER = "ce3f08c2cbc3be62c27ca95e97064254448872a9dbed824214d60f63d8905ca3"
ASSETS = {
    "windows": "agentspads-windows-x64.exe",
    "macos": "agentspads-macos-arm64.zip",
    "android": "agentspads.apk",
}


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def check_android(version, build):
    tools = Path(os.environ["ANDROID_HOME"]) / "build-tools"
    installed = [p for p in tools.iterdir() if re.fullmatch(r"\d+\.\d+\.\d+", p.name)]
    require(installed, "Android build-tools are missing")
    directory = max(installed, key=lambda p: tuple(map(int, p.name.split("."))))
    apk = ASSETS["android"]
    signer = directory / ("apksigner.bat" if os.name == "nt" else "apksigner")
    certs = subprocess.check_output([signer, "verify", "--print-certs", apk], text=True)
    hashes = re.findall(r"^Signer #\d+ certificate SHA-256 digest: ([0-9a-f]+)$", certs, re.M | re.I)
    require([h.lower() for h in hashes] == [ANDROID_SIGNER], "Android signing identity changed")
    aapt = directory / ("aapt.exe" if os.name == "nt" else "aapt")
    badging = subprocess.check_output([aapt, "dump", "badging", apk], encoding="utf-8")
    identity = f"package: name='app.agentspads' versionCode='{build}' versionName='{version}'"
    require(badging.startswith(identity), "Android application ID or version mismatch")
    require("native-code: 'arm64-v8a'" in badging, "Android APK lacks arm64-v8a")


def check_manifest(version, build):
    tag = os.environ["RELEASE_TAG"]
    root = f"https://github.com/{os.environ['GITHUB_REPOSITORY']}/releases"
    data = json.loads(Path("agentspads-update.json").read_text(encoding="utf-8"))
    require(data["schema"] == 1 and data["version"] == version and
            data["tag_name"] == tag == f"v{version}", "Unexpected release tag or version")
    require(data["release_url"] == f"{root}/tag/{tag}", "Unexpected release URL")
    require(data["assets"].keys() == ASSETS.keys(), "Unexpected update platforms")
    for platform, name in ASSETS.items():
        asset = data["assets"][platform]
        require(asset["name"] == name and asset["url"] == f"{root}/download/{tag}/{name}",
                f"Unexpected {platform} update target")
        require(Path(name).stat().st_size > 0, f"Empty asset: {name}")
        with open(name, "rb") as package:
            digest = hashlib.file_digest(package, "sha256").hexdigest()
        require(asset["sha256"] == digest, f"Digest mismatch: {name}")
    with zipfile.ZipFile(ASSETS["macos"]) as archive:
        plist = plistlib.loads(archive.read("AgentsPads.app/Contents/Info.plist"))
        require(plist["CFBundleIdentifier"] == "app.agentspads" and
                plist["CFBundleShortVersionString"] == version and
                plist["CFBundleVersion"] == build, "macOS bundle version mismatch")
        require(archive.getinfo("AgentsPads.app/Contents/MacOS/agentpad").file_size > 0,
                "macOS executable missing")


if __name__ == "__main__":
    check = {"android": check_android, "manifest": check_manifest}[sys.argv[1]]
    check(os.environ["AGENTPAD_VERSION"], os.environ["GITHUB_RUN_NUMBER"])
    print(f"Verified {sys.argv[1]} for v{os.environ['AGENTPAD_VERSION']}.")
