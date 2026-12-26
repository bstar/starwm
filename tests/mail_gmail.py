"""Gmail transport tests with synthetic MIME messages and no network access."""
from email.message import EmailMessage
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "share/starmail"))
import gmail


class MailTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        state = patch.object(gmail, "state_dir", return_value=self.root)
        state.start()
        self.addCleanup(state.stop)
        self.g = gmail.Gmail("reader@example.org", "fixture")
        self.g.client = Mock()
        self.g.client.select.return_value = ("OK", [b"190"])
        self.mid = "9007199254740998"
        self.meta = b"1 (X-GM-MSGID 9007199254740998 X-GM-THRID 123 RFC822.SIZE 900 FLAGS ()"
        self.msg = EmailMessage()
        self.msg["From"] = "Coast Club <club@example.org>"
        self.msg["Reply-To"] = "editor@example.org"
        self.msg["To"] = self.g.address
        self.msg["Subject"] = "Friday dispatch"
        self.msg["Message-ID"] = "<fixture@example.org>"
        self.msg["List-Unsubscribe"] = "<https://example.org/leave>"
        self.msg.set_content("Friday")
        self.msg.add_alternative('<b>Friday</b><img src="cid:img">', subtype="html")
        self.msg.get_payload()[1].add_related(b"image", maintype="image", subtype="png", cid="<img>")
        self.msg.add_attachment(b"notes", maintype="application", subtype="pdf", filename="notes.pdf")
        self.row = gmail.header(self.meta, self.msg)
        self.g.known[self.mid] = self.row

    def test_sender_face_is_a_small_embedded_png(self):
        face = ("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR4"
                "2mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")
        self.msg["Face"] = face[:48] + "  " + face[48:]
        self.assertEqual(gmail.header(self.meta, self.msg)["face"], "data:image/png;base64," + face)
        for invalid in ("https://example.org/pixel", "aGVsbG8=", face * 50, "AAAA==!"):
            self.msg.replace_header("Face", invalid)
            self.assertIsNone(gmail.header(self.meta, self.msg)["face"])

    def test_preview_keeps_flags_and_attachments(self):
        self.g.client.uid.side_effect = [("OK", [b"18"]), ("OK", [(b"18", self.msg.as_bytes())]), ("OK", [b"18"])]
        msg = self.g.read(self.mid)
        self.g.client.select.assert_called_once_with(self.g.all_mail, readonly=True)
        self.assertEqual(self.g.client.uid.call_args_list[1].args, ("FETCH", b"18", "(BODY.PEEK[])"))
        self.assertEqual(msg["replyTo"], "editor@example.org")
        self.assertIn("<b>Friday</b>", msg["body"]["html"])
        self.assertEqual(msg["body"]["plain"].strip(), "Friday")
        self.assertTrue(msg["body"]["images"]["img"].startswith("data:image/png;base64,"))
        self.assertEqual(msg["body"]["files"], ["notes.pdf"])
        dest = self.root / "notes.pdf"
        self.g.save_part(self.mid, 0, dest)
        self.assertEqual(dest.read_bytes(), b"notes")
        with self.assertRaises(FileExistsError):
            self.g.save_part(self.mid, 0, dest)

    def test_header_paging(self):
        self.g.client.fetch.return_value = ("OK", [(self.meta, self.msg.as_bytes())])
        rows, more = self.g.listing(offset=80)
        ids, fields = self.g.client.fetch.call_args.args
        self.assertEqual(ids, "31:110")
        self.assertIn("BODY.PEEK[HEADER.FIELDS", fields)
        self.assertIn("X-GM-LABELS", fields)
        self.assertTrue(more)
        self.assertTrue(rows[0]["unread"])
        self.assertEqual(rows[0]["id"], self.mid)
        self.assertEqual(rows[0]["route"], "feed")
        self.g.listing(offset=160)
        self.assertEqual(self.g.client.fetch.call_args.args[0], "1:30")
        self.msg.replace_header("Subject", "Your order was shipped")
        self.assertEqual(gmail.bucket(self.msg), "paper")

    def test_labels_and_localized_mailbox(self):
        name = 'Café & "Work" (2026)'
        mailbox = rb'"Caf&AOk- &- \"Work\" (2026)"'
        self.g.client.list.return_value = ("OK", [
            rb'(\HasNoChildren) "/" "INBOX"',
            rb'(\HasNoChildren \All) "/" "[Gmail]/All Mail"',
            rb'(\Important) "/" "[Gmail]/Important"',
            rb'(\NoSelect) "/" "Folder"',
            rb'(\HasNoChildren) "/" ' + mailbox])
        self.g.load_labels()
        self.assertEqual(set(self.g.labels), {"Important", name})
        meta = self.meta + rb' X-GM-LABELS (\Important \Inbox ' + mailbox + b')'
        self.g.client.fetch.return_value = ("OK", [(meta, self.msg.as_bytes())])
        rows, _ = self.g.listing("label", query=name)
        self.g.client.select.assert_called_once_with(mailbox.decode(), readonly=True)
        self.assertEqual(rows[0]["labels"], ["Important", name])
        with self.assertRaises(gmail.MailError):
            self.g.listing("label", query="unknown")

    def test_reply_all_deduplicates_and_excludes_self(self):
        self.msg.replace_header("To", "My.Name+list@gmail.com, Someone <other@example.org>, editor@example.org")
        self.msg["Cc"] = "OTHER@example.org, myname@googlemail.com, Team <team@example.org>"
        self.msg["Bcc"] = "private@example.org"
        result = gmail.reply_recipients(self.msg, "myname@gmail.com")
        self.assertEqual(result, dict(replyTo="editor@example.org",
                                      replyAllTo="editor@example.org, other@example.org",
                                      replyAllCc="team@example.org"))
        self.msg.replace_header("Reply-To", "myname@gmail.com")
        self.assertEqual(gmail.reply_recipients(self.msg, "myname@gmail.com")["replyAllTo"],
                         "other@example.org, editor@example.org")

    def test_image_aliases_and_preference(self):
        part = next(p for p in self.msg.walk() if p.get_content_type() == "image/png")
        part["X-Attachment-Id"] = "embedded"
        part["Content-Location"] = "images/photo.png"
        images = gmail.content(self.msg)["images"]
        self.assertEqual(images["embedded"], images["img"])
        self.assertEqual(images["images/photo.png"], images["img"])
        self.g.library.edit("images", {}, False)
        self.assertFalse(gmail.Library(self.g.address).data["images"])

    def test_sender_rules_are_local_and_thread_queues_persist(self):
        lib = self.g.library
        lib.apply([self.row], learn=True)
        lib.edit("screen", {}, True)
        stranger = dict(self.row, address="new@example.org", thread="321")
        lib.apply([stranger], learn=True)
        self.assertEqual(stranger["route"], "screen")
        lib.edit("route", self.row, "imbox")
        lib.edit("later", self.row, True)
        lib.edit("aside", stranger, True)
        restored = gmail.Library(self.g.address)
        restored.apply([self.row, stranger])
        self.assertEqual(self.row["route"], "imbox")
        self.assertTrue(self.row["later"])
        self.assertTrue(stranger["aside"])
        self.assertFalse(stranger["later"])
        self.assertEqual(restored.path.stat().st_mode & 0o777, 0o600)
        self.assertNotIn(self.row["subject"], restored.path.read_text())
        self.assertFalse(self.g.client.mock_calls)

    def test_explicit_write_actions(self):
        for action, value, op, target in [
            ("starred", True, "+FLAGS.SILENT", "(\\Flagged)"),
            ("unread", False, "+FLAGS.SILENT", "(\\Seen)"),
            ("unread", True, "-FLAGS.SILENT", "(\\Seen)"),
            ("archive", True, "-X-GM-LABELS", "(\\Inbox)"),
        ]:
            self.g.client.uid.side_effect = [("OK", [b"18"]), ("OK", [])]
            self.g.flag(self.mid, action, value)
            self.g.client.select.assert_called_with(self.g.all_mail, readonly=False)
            self.g.client.uid.assert_called_with("STORE", b"18", op, target)

    @patch("gmail.smtplib.SMTP_SSL")
    def test_reply_threading(self, smtp):
        self.g.opened = (self.mid, self.msg)
        with self.assertRaises(gmail.MailError):
            self.g.send("demo@example.org\nBcc: extra@example.org", "Subject", "Body", self.mid)
        with self.assertRaises(gmail.MailError):
            self.g.send("demo@example.org", "Subject", "Body", self.mid, "extra@example.org\nBcc: other@example.org")
        smtp.assert_not_called()
        transport = smtp.return_value.__enter__.return_value
        transport.send_message.return_value = {}
        self.g.send("editor@example.org", "Re: Friday dispatch", "Thanks!", self.mid, "cc@example.org")
        sent = transport.send_message.call_args.args[0]
        self.assertEqual(sent["Cc"], "cc@example.org")
        self.assertEqual(sent["In-Reply-To"], self.msg["Message-ID"])
        self.assertIn(self.msg["Message-ID"], sent["References"])
        self.assertEqual(sent.get_content().strip(), "Thanks!")


if __name__ == "__main__":
    unittest.main()
