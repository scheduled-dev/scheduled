"""Configuration source, exposure, and admission tests."""

import json
from pathlib import Path
import tempfile
import unittest

from scheduled_config.runtime import ConfigError, dotenv, resolve


ROOT = Path(__file__).resolve().parents[2]
REGISTRY = json.loads((ROOT / "config/registry.json").read_text())
BASE = {
    "SCHEDULED_ENVIRONMENT": "test",
    "SCHEDULED_CONFIG_VERSION": "test.1",
    "SCHEDULED_RELEASE_ID": "synthetic-test-revision",
    "SCHEDULED_POLICY_REVISION": "fixture.policy.1",
    "SCHEDULED_SERVICE_KEY": "synthetic-key-canary",
    "SCHEDULED_SERVICE_CERT": "synthetic-cert-canary",
    "SCHEDULED_SERVICE_CA": "synthetic-trust-canary",
}


class RuntimeTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def profile_file(self, name, value):
        path = self.root / name
        path.write_text(value)
        path.chmod(0o600)
        return path

    def test_protected_file_and_value_resolve_identically(self):
        inputs = dict(BASE)
        secret = inputs.pop("SCHEDULED_SERVICE_KEY")
        self.profile_file("key", secret + "\n")
        inputs["SCHEDULED_SERVICE_KEY_FILE"] = "key"
        direct = resolve("connectors", BASE, self.root, REGISTRY)
        resolved = resolve("connectors", inputs, self.root, REGISTRY)
        self.assertEqual(
            direct["SCHEDULED_SERVICE_KEY"], resolved["SCHEDULED_SERVICE_KEY"]
        )
        self.assertNotIn(secret, repr(resolved))
        with self.assertRaises(KeyError):
            _ = resolved["SCHEDULED_OLLAMA_API_KEY"]

    def test_multiple_sources_fail_before_reading(self):
        inputs = dict(BASE, SCHEDULED_SERVICE_KEY_FILE="missing")
        with self.assertRaisesRegex(
            ConfigError, "SCHEDULED_SERVICE_KEY: multiple sources"
        ):
            resolve("connectors", inputs, self.root, REGISTRY)

    def test_file_permissions_and_symlinks_fail(self):
        inputs = dict(BASE)
        inputs.pop("SCHEDULED_SERVICE_KEY")
        inputs["SCHEDULED_SERVICE_KEY_FILE"] = "key"
        key = self.profile_file("key", "synthetic-secret")
        key.chmod(0o644)
        with self.assertRaisesRegex(ConfigError, "private regular file"):
            resolve("connectors", inputs, self.root, REGISTRY)
        key.rename(self.root / "elsewhere")
        key.symlink_to(self.root / "elsewhere")
        with self.assertRaisesRegex(ConfigError, "protected file is unreadable"):
            resolve("connectors", inputs, self.root, REGISTRY)

    def test_production_rejects_direct_secrets(self):
        inputs = dict(BASE, SCHEDULED_ENVIRONMENT="production")
        with self.assertRaisesRegex(
            ConfigError, "secret requires a protected file"
        ) as error:
            resolve("connectors", inputs, self.root, REGISTRY)
        self.assertNotIn(BASE["SCHEDULED_SERVICE_KEY"], str(error.exception))

    def test_disabled_processor_needs_no_key(self):
        configuration = resolve("intelligence", BASE, self.root, REGISTRY)
        self.assertFalse(configuration["SCHEDULED_MODEL_ENABLED"])
        self.assertIsNone(configuration["SCHEDULED_OLLAMA_API_KEY"])
        self.assertEqual(configuration["SCHEDULED_LIVE_CAP_NANOUSD"], 0)

    def test_enabled_processor_requires_dependencies(self):
        inputs = dict(BASE, SCHEDULED_MODEL_ENABLED="true")
        with self.assertRaisesRegex(
            ConfigError, "SCHEDULED_OLLAMA_API_KEY: required setting"
        ):
            resolve("intelligence", inputs, self.root, REGISTRY)

    def test_enabled_sync_with_approved_origin_still_needs_egress(self):
        inputs = dict(
            BASE,
            SCHEDULED_SYNC_ENABLED="true",
            SCHEDULED_DOMAIN_ADDRESS="mock:443",
            SCHEDULED_STALWART_ORIGINS='["https://synthetic.invalid"]',
        )
        with self.assertRaisesRegex(
            ConfigError, "SCHEDULED_SYNC_ENABLED: external egress is disabled"
        ):
            resolve("connectors", inputs, self.root, REGISTRY)

    def test_reject_obsolete_window_and_out_of_bounds_retries(self):
        with self.assertRaisesRegex(ConfigError, "unknown or obsolete setting"):
            resolve(
                "intelligence", dict(BASE, MAIL_LOOKBACK_DAYS="90"), self.root, REGISTRY
            )
        with self.assertRaisesRegex(
            ConfigError, "SCHEDULED_OLLAMA_ATTEMPTS: expected 1 through 2"
        ):
            resolve(
                "intelligence",
                dict(BASE, SCHEDULED_OLLAMA_ATTEMPTS="3"),
                self.root,
                REGISTRY,
            )

    def test_reject_catalog_model_suffix(self):
        inputs = dict(BASE, SCHEDULED_OLLAMA_MODEL="deepseek-v4.1-flash:1214-cloud")
        with self.assertRaisesRegex(
            ConfigError, "model is outside the approved catalog"
        ):
            resolve("intelligence", inputs, self.root, REGISTRY)

    def test_mixed_managed_secret_sources_fail(self):
        inputs = dict(
            BASE, SCHEDULED_JEV_API_KEY_FILE="missing", SCHEDULED_JEV_KEY_REF="ref"
        )
        with self.assertRaisesRegex(
            ConfigError, "SCHEDULED_JEV_API_KEY: multiple sources"
        ):
            resolve("intelligence", inputs, self.root, REGISTRY)

    def test_dotenv_does_not_expand_values(self):
        path = self.profile_file("env", 'SCHEDULED_CONFIG_VERSION="${TEST}"\n')
        self.assertEqual(dotenv(path), {"SCHEDULED_CONFIG_VERSION": "${TEST}"})
        path.write_text("SCHEDULED_TEST_CLOCK=first\nSCHEDULED_TEST_CLOCK=second\n")
        with self.assertRaisesRegex(
            ConfigError, "invalid or duplicate setting at line 2"
        ):
            dotenv(path)


if __name__ == "__main__":
    unittest.main()
