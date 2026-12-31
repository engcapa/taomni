"""A peer leaving between commands or during IDLE cannot create a reply."""
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import Mock, patch

from qa_ui_auto.mail_fake_server import FakeMailState, _ImapHandler


def handler(lines):
    connection = _ImapHandler.__new__(_ImapHandler)
    state = FakeMailState()
    connection.connection = object()
    connection.rfile = Mock()
    connection.rfile.readline.side_effect = lines
    connection.server = SimpleNamespace(state=state)
    connection.send = Mock()
    return connection


class ImapDisconnectTest(TestCase):
    def test_a_reset_while_waiting_for_the_next_command_is_eof(self):
        client = handler([ConnectionResetError(10054, "peer closed")])
        client.handle()
        client.send.assert_called_once_with("* OK Taomni QA fake IMAP ready\r\n")
        self.assertEqual(client.server.state.log, [])

    def test_idle_removes_the_waiter_and_never_acknowledges_a_disconnect(self):
        for final in [b"", ConnectionResetError(10054, "peer closed"), b"DONE\r\n"]:
            client = handler([b"a1 IDLE\r\n", final, b""])
            with self.subTest(final=final), patch("select.select", return_value=([client.connection], [], [])):
                client.handle()
                self.assertEqual(client.server.state.idle_waiters, [])
                client.send.assert_any_call("+ idling\r\n")
                self.assertEqual([call.args for call in client.send.call_args_list[2:]],
                                 [("a1 OK idle done\r\n",)] if final == b"DONE\r\n" else [])

    def test_non_disconnect_errors_and_interrupted_literals_are_not_accepted_as_eof(self):
        client = handler([TimeoutError("fixture deadline")])
        with self.assertRaises(TimeoutError):
            client.handle()
        client = handler([b"a3 APPEND INBOX {7+}\r\n"])
        client.rfile.read.side_effect = ConnectionResetError(10054, "body interrupted")
        with self.assertRaises(ConnectionResetError):
            client.handle()
