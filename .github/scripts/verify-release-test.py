"""Regression coverage for the published Android certificate check."""

from pathlib import Path
import runpy
import unittest


release = runpy.run_path(str(Path(__file__).with_name("verify-release.py")))
certificate = release["ANDROID_SIGNER"]
check_signer = release["check_android_signer"]


class AndroidSignerTest(unittest.TestCase):
    def test_build_tools_36_and_37(self):
        # The same v0.2.8 APK prints these two different signer labels.
        for prefix in ("Signer #1", "V2 Signer:"):
            with self.subTest(prefix=prefix):
                check_signer(f"{prefix} certificate DN: example\r\n"
                             f"{prefix} certificate SHA-256 digest: {certificate}\r\n"
                             f"{prefix} certificate SHA-1 digest: ignored\r\n")

    def test_rejects_missing_wrong_or_extra_signers(self):
        line = f"V2 Signer: certificate SHA-256 digest: {certificate}"
        for output in ("", line[:-1], line.replace(certificate, "0" * 64),
                       line.replace("V2 Signer:", "Unknown:"),
                       f"{line}\n{line}", f"{line}\nSigner #2 certificate SHA-256 digest: {'0' * 64}"):
            with self.subTest(output=output), self.assertRaises(SystemExit):
                check_signer(output)


if __name__ == "__main__":
    unittest.main()
