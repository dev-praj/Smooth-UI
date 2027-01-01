"""Tests for laptop commands. No device changes or system commands are executed."""
import unittest
from unittest.mock import patch

import system


class SystemCommandTests(unittest.TestCase):
    def test_levels(self):
        self.assertEqual(system.change_level("volume up", "volume"), (10, False))
        self.assertEqual(system.change_level("set brightness to 35", "brightness"), (35, True))
        self.assertIsNone(system.change_level("hello", "volume"))

    def test_restart_requires_confirmation(self):
        with patch("system.subprocess.run") as run:
            self.assertEqual(system.run("restart", lambda _: False), "Okay, I won't.")
            run.assert_not_called()
            self.assertIn("Restarting", system.run("restart", lambda _: True))
            self.assertEqual(run.call_args.args[0], ["shutdown", "/r", "/t", "30"])

    def test_unrelated_commands_do_nothing(self):
        with patch("system.subprocess.run") as run:
            self.assertIsNone(system.run("hello", lambda _: self.fail("Unexpected confirmation")))
            run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
