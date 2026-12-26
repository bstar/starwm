"""Offline smoke test of the real WebKit panel. Run on a disposable Wayland display."""
from pathlib import Path
import sys
import tempfile
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "share/starmail"))
import gmail
import panel
from panel import Gdk, GLib, Gtk


class Fixture:
    def __init__(self, root):
        self.library = gmail.Library("demo@example.org", root)
        self.rows = [dict(id=str(9007199254740993 + i), thread=str(i), name="Test <sender>",
                          address=f"sender{i}@example.org", recipient="me@example.org",
                          subject="Hello <script> & welcome", date=1000-i, unread=True,
                          starred=False, bucket=category)
                     for i, category in enumerate(("imbox", "feed", "paper") + ("imbox",)*33)]
        self.known = {r["id"]: r for r in self.rows}
        self.client = None
        self.labels = {'Project / Design & "Art"': 'test'}
        self.rows[10]["labels"] = list(self.labels)
        self.sent = []
        self.reads = []

    def listing(self, box, query, limit, offset):
        rows = self.library.apply(self.rows, learn=True)
        if box in ("later", "aside"):
            rows = [r for r in rows if r[box]]
        if box == "label":
            rows = [r for r in rows if query in r.get("labels", [])]
        return rows, False

    def unread(self):
        return 3

    def read(self, mid):
        self.reads.append(mid)
        row = self.known[mid]
        return dict(replyTo=row["address"], replyAllTo=row["address"] + ", to@example.org",
                    replyAllCc="cc@example.org", conversation=[row], body=dict(
            html='<body bgcolor="#ffeecc"><table width="640"><tr><td>Testing</td></tr></table>'
                 '<img src="cid:local%40id"><img width="1" height="1" src="https://example.invalid/tracker">'
                 '<a target="_blank" href="https://links.test/a%2Fb?one=1&amp;two=2#part">Open link</a>'
                 '<script>window.webkit.messageHandlers.mail.postMessage("fail")</script>'
                 '<form><input></form><a href="javascript:alert(1)">bad</a>'
                 '<iframe src="https://example.invalid/"></iframe></body>',
            plain="Plain message (https://links.test/doc_(one)).", files=[],
            images={"local@id":"data:image/png;base64,AA=="}))

    def send(self, to, subject, body, mid, cc):
        self.sent.append((to, subject, body, mid, cc))


class MockWorker(panel.Worker):
    def connect(self, req):
        return dict(address="me@example.org")


# The bridge works only in the isolated top frame. Exercise the same controls as
# a click, waiting for each async step before making the next request.
STEPS = [
    ("""q('[data-box=inbox].active') && q('.letter') && !q('iframe') &&
        q('#reader').hidden && q('#mailboxes').offsetWidth === innerWidth &&
        q('#boxes').scrollWidth <= innerWidth && document.querySelectorAll('.letter').length === 36 &&
        q('.letter .tag').textContent === 'Project / Design & "Art"' &&
        q('.letter .avatar.ready .logo')?.naturalWidth === 32 &&
        !q('.letter:nth-of-type(4) .avatar.ready') """,
     """q('#list').scrollTop = 540;
        window.scrollBefore = q('#list').scrollTop;
        document.querySelectorAll('.letter')[10].click()"""),
    ("""q('iframe') && q('#heading h1').textContent === 'Hello <script> & welcome'
        && q('#reader').offsetWidth === innerWidth && q('#mailboxes').inert
        && q('#tools').scrollWidth <= innerWidth && q('#back').offsetWidth > 0
        && q('[data-action=close]').offsetWidth > 0 && !q('#heading script') && q('iframe').getAttribute('sandbox') === ''
        && !q('iframe').srcdoc.match(/example.invalid|<script|<form|<iframe|javascript:/)
        && q('iframe').srcdoc.includes(document.baseURI + 'open#' + encodeURIComponent('https://links.test/a%2Fb?one=1&two=2#part'))
        && q('iframe').srcdoc.includes('data:image/png;base64')
        && q('iframe').srcdoc.includes('min(100%, 640px)') && q('#heading .tag')""",
     "click('[data-action=photo]')"),
    ("q('#senderPhoto').open && q('#resetPhoto').hidden && q('#photoAddress').textContent === 'sender10@example.org'",
     "click('#choosePhoto')"),
    ("""!q('#senderPhoto').open && q('#heading .avatar.ready img')?.naturalWidth === 32 &&
        q('.letter.selected .avatar.ready img')?.naturalHeight === 32""", "click('[data-action=replyAll]')"),
    ("""q('#compose').open && q('#to').value === 'sender10@example.org, to@example.org'
        && q('#cc').value === 'cc@example.org'""", "click('#cancel');click('[data-action=reply]')"),
    ("q('#compose').open && q('#to').value === 'sender10@example.org' && !q('#cc').value",
     "click('#cancel');click('[data-action=plain]')"),
    ("""q('pre')?.textContent === 'Plain message (https://links.test/doc_(one)).'
        && q('pre a').textContent === 'https://links.test/doc_(one)'
        && q('pre a').href === document.baseURI + 'open#' + encodeURIComponent('https://links.test/doc_(one)')""",
     "click('[data-action=plain]')"),
    ("q('iframe')", "click('#back')"),
    ("""!q('iframe') && q('#reader').hidden && !q('#mailboxes').inert &&
        q('#list').scrollTop === scrollBefore && document.activeElement === q('.letter.selected')""",
     "click('[data-box=feed]')"),
    ("q('[data-box=feed].active') && q('.letter') && !q('iframe')", "click('.letter')"),
    ("q('iframe') && q('#route').value === 'feed'", "click('[data-action=close]')"),
    ("q('#reader').hidden && q('[data-box=feed].active')", "click('[data-box=paper]')"),
    ("q('[data-box=paper].active') && !q('iframe')", "click('.letter')"),
    ("q('iframe') && q('#route').value === 'paper'", "click('[data-action=later]')"),
    ("q('#queues .num')?.textContent === '1'", "document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape'}))"),
    ("q('#reader').hidden && q('[data-box=paper].active')", "click('#more')"),
    ("!q('#extra').hidden", "click(q('#queues').offsetWidth ? '#queues [data-box=later]' : '#extra [data-box=later]')"),
    ("q('[data-action=focus]') && !q('iframe')", "click('[data-action=focus]')"),
    ("q('#compose').open && q('#to').value === 'sender2@example.org'",
     "q('#body').value='Mock reply';click('#send')"),
    ("!q('#compose').open && !q('#queues .num') && !q('.letter')", "click('#more')"),
    ("!q('#extra').hidden", "click('[data-box=screen]')"),
    ("q('[data-action=screen]') && !q('#refresh.busy')", "click('[data-action=screen]')"),
    ("q('[data-action=screen].on')", "click('#home')"),
    ("q('[data-box=inbox].active') && q('.letter') && !q('#refresh.busy')", "click('#more');click('[data-box=imbox]')"),
    ("q('.letter') && !q('iframe')", "click('.letter')"),
    ("q('iframe') && q('#route').value === 'imbox'",
     "q('#route').value='quiet';q('#route').dispatchEvent(new Event('change',{bubbles:true}))"),
    ("q('#reader').hidden && !q('iframe')", "click('#more');click('[data-box=quiet]')"),
    ("q('.letter') && !q('iframe')", "click('.letter')"),
    ("q('iframe') && q('#route').value === 'quiet'", "click('[data-action=aside]')"),
    ("q('[data-box=aside] .num')?.textContent === '1'", "q('iframe').focus();window.escapeFromEmail()"),
    ("q('#reader').hidden && !q('iframe')", "click('#home');click('.letter');click('#back')"),
    ("!q('iframe') && !q('#mailboxes').inert", "click('#refresh')"),
    ("!q('#refresh.busy') && !q('iframe') && q('#reader').hidden", "click('#more');click('#extra [data-label]')"),
    ("document.querySelectorAll('.letter').length === 1 && q('#summary strong').textContent === q('.letter .tag').textContent",
     "click('.letter')"),
    ("q('iframe') && q('#heading .tag')", "click('#heading .tag')"),
    ("q('.letter') && q('#reader').hidden && !q('#refresh.busy')", "click('#more');click('[data-action=autoImages]')"),
    ("q('[data-action=autoImages]').getAttribute('aria-pressed') === 'false'", "click('.letter')"),
    ("q('iframe') && !q('iframe').srcdoc.includes('img-src data: https:') && q('#heading .avatar.ready img')",
     "click('[data-action=images]')"),
    ("q('iframe').srcdoc.includes('img-src data: https:')", "q('iframe').focus()"),
    ("document.activeElement === q('iframe')", 8),
    ("q('#reader').hidden && q('#summary strong') && !q('iframe')", 9),
    ("q('iframe') && q('#heading .tag')", 8),
    ("q('#reader').hidden && q('#summary strong')", 8),
    ("q('[data-box=inbox].active') && q('.letter') && !q('#refresh.busy')", 9),
    ("q('#summary strong') && !q('#refresh.busy') && document.querySelectorAll('.letter').length === 1", 9),
    ("q('iframe') && q('#heading .tag') && q('#heading .avatar.ready img')", "click('[data-action=photo]')"),
    ("q('#senderPhoto').open && !q('#resetPhoto').hidden", "click('#resetPhoto')"),
    ("!q('#senderPhoto').open && !q('.avatar img') && q('.portrait .avatar span').textContent === 'T<'", ""),
]


def main(root):
    worker = MockWorker()
    worker.account = Fixture(root)
    for i, domain in ((0, 'alerts.github.com'), (1, 'github.com'), (3, 'openai.com')):
        worker.account.rows[i]["address"] = f"demo{i}@{domain}"
    photo = panel.avatars.GdkPixbuf.Pixbuf.new(panel.avatars.GdkPixbuf.Colorspace.RGB, False, 8, 32, 32)
    photo.fill(0xff5577ff)
    path = str(root / "photo.png")
    photo.savev(path, "png", [], [])
    chooser = Mock()
    chooser.run.return_value = Gtk.ResponseType.ACCEPT
    chooser.get_filename.return_value = path
    logos = []

    def mock_logo(session, domain, done):
        logos.append(domain)
        done(panel.avatars.png_uri(Path(path).read_bytes()) if domain == 'github.com' else None)

    app = panel.Panel(worker)
    # Reader links must leave WebKit only in response to a user's click.
    decision = Mock()
    action = decision.get_navigation_action.return_value
    action.get_navigation_type.return_value = panel.WebKit.NavigationType.LINK_CLICKED
    request = action.get_request.return_value
    kind = panel.WebKit.PolicyDecisionType.NAVIGATION_ACTION
    with patch.object(panel.Gio.AppInfo, 'launch_default_for_uri', return_value=True) as launch:
        request.get_uri.return_value = panel.LINK + "https%3A%2F%2Flinks.test%2Fa%252Fb%3Fx%3D1%26y%3D2%23part"
        action.is_user_gesture.return_value = False
        assert app.policy(app.view, decision, kind)
        launch.assert_not_called()
        action.is_user_gesture.return_value = True
        assert app.policy(app.view, decision, kind)
        launch.assert_called_once_with("https://links.test/a%2Fb?x=1&y=2#part", None)
        for blocked in ("file:///tmp/local", "javascript:alert(1)", "data:text/plain,hello"):
            request.get_uri.return_value = panel.LINK + blocked
            assert app.policy(app.view, decision, kind)
        assert launch.call_count == 1
        assert decision.ignore.call_count == 5
    index = 0
    attempts = 0

    def step():
        nonlocal attempts
        attempts += 1
        if attempts > 100:
            Gtk.main_quit()
            return False
        condition, action = STEPS[index]
        code = """(() => {
          const q = s => document.querySelector(s), click = s => q(s).click();
          if (!(%s)) return false;
          %s
          return true;
        })()""" % (condition, action if isinstance(action, str) else "")
        app.view.evaluate_javascript(code, -1, panel.WORLD, None, None, result)
        return False

    def result(view, task):
        nonlocal index, attempts
        try:
            if view.evaluate_javascript_finish(task).to_boolean():
                action = STEPS[index][1]
                if isinstance(action, int):
                    for signal, kind in (("button-press-event", Gdk.EventType.BUTTON_PRESS),
                                         ("button-release-event", Gdk.EventType.BUTTON_RELEASE)):
                        event = Gdk.Event.new(kind)
                        event.button.button = action
                        event.button.window = view.get_window()
                        event.button.x, event.button.y = 120, 450
                        assert view.emit(signal, event)
                index += 1
                attempts = 0
        except GLib.Error:
            Gtk.main_quit()
            return
        if index == len(STEPS):
            Gtk.main_quit()
        else:
            GLib.timeout_add(35, step)

    GLib.timeout_add(300, step)
    GLib.timeout_add_seconds(12, Gtk.main_quit)
    with patch.object(panel.avatars, 'fetch_logo', mock_logo), patch.object(
            Gtk.FileChooserNative, 'new', return_value=chooser):
        Gtk.main()
    assert index == len(STEPS), f"Failed at step {index + 1}"
    assert sorted(logos) == ['github.com', 'openai.com'], logos
    assert not panel.avatars.photo_path(worker.account.library, "sender10@example.org").exists()
    assert worker.account.reads[0] == worker.account.rows[10]["id"], "Inbox auto-opened an email"
    assert app.window.get_title() == "(3) Mail"
    assert worker.account.sent == [("sender2@example.org", "Re: Hello <script> & welcome",
                                    "Mock reply", "9007199254740995", "")]
    print("Mail panel passed avatars, layout, reader, labels, Reply All, mock send and mouse history checks.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        main(Path(temp))
