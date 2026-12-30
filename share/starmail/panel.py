"""Keep the native message bridge isolated from the sandboxed email document."""
import imaplib
import json
from pathlib import Path
import queue
import smtplib
import threading
from urllib.parse import unquote, urlsplit

import gi
gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import Gdk, Gio, GLib, Gtk, WebKit2 as WebKit

import avatars
import gmail

ROOT = Path(__file__).parent
SHELL = "https://mail.playtronics.invalid/"
LINK = SHELL + "open#"
WORLD = "PlaytronicsMail"


class Worker:
    def __init__(self):
        self.account = None

    def connect(self, request):
        address, service = gmail.saved_account()
        new = "password" in request
        if new:
            address = request["address"].strip()
            password = request["password"].replace(" ", "")
        else:
            password = gmail.keyring(address, service) if address else None
        if not password or not address:
            raise gmail.MailError("Connect your Gmail account to start reading.")
        account = gmail.Gmail(address, password)
        try:
            account.login()
            if new:
                if not gmail.keyring(address, "starmail", password):
                    raise gmail.MailError("Unlock the desktop keyring and try again.")
                root = gmail.state_dir()
                root.mkdir(parents=True, exist_ok=True, mode=0o700)
                (root / "account").write_text(address)
        except Exception:
            account.close()
            raise
        if self.account:
            self.account.close()
        self.account = account
        return dict(address=address)

    def dispatch(self, req):
        op = req["op"]
        if op == "connect":
            return self.connect(req)
        account = self.account
        if not account:
            raise gmail.MailError("Connect Gmail first.")
        mid = req.get("mid")
        if op == "read":
            data = account.read(mid)
            data["avatars"] = avatars.sources(account.library, data["conversation"])
            return data
        if op == "photo":
            row = account.known.get(mid)
            if not row or not row["address"]:
                raise gmail.MailError("This message has no sender address.")
            avatars.set_photo(account.library, row["address"], req["source"])
            return dict(avatars=avatars.sources(account.library, [row]))
        if op == "save":
            account.save_part(mid, req["index"], req["dest"])
            return {}
        if op == "send":
            account.send(req["to"], req["subject"], req["body"], mid, req.get("cc", ""))
            return {}
        if op == "flag":
            account.flag(mid, req["action"], req["value"])
            return {}
        if op == "edit":
            account.library.edit(req["action"], account.known.get(mid, {}), req["value"])
            account.library.apply(list(account.known.values()))
            data = {}
        elif op == "list":
            if req.get("refreshLabels") and account.client:
                account.load_labels()
            rows, more = account.listing(req["box"], req["query"], req["limit"], req["offset"])
            data = dict(rows=rows, more=more, unread=account.unread(), avatars=avatars.sources(account.library, rows),
                        labels=sorted(account.labels, key=str.casefold))
        else:
            raise gmail.MailError("Unknown mail action.")
        lib = account.library.data
        data["library"] = dict(screen=lib["screen"], later=len(lib["later"]), aside=len(lib["aside"]),
                               images=lib.get("images", True))
        return data

    def execute(self, request):
        try:
            try:
                return dict(data=self.dispatch(request))
            except imaplib.IMAP4.abort:
                # A sleeping desktop can outlive a Gmail session. Never retry
                # mutations or an SMTP send on a broken connection.
                if request["op"] not in ("list", "read"):
                    raise
                self.account.close()
                return dict(data=self.dispatch(request))
        except gmail.MailError as exc:
            return dict(error=str(exc))
        except FileExistsError:
            return dict(error="A file with that name exists. Choose another name.")
        except smtplib.SMTPRecipientsRefused:
            return dict(error="Gmail declined the recipient. Check the address.")
        except (imaplib.IMAP4.error, OSError, smtplib.SMTPException):
            if request["op"] == "connect":
                return dict(error="Gmail couldn’t connect. Check the network and app password.")
            if self.account:
                self.account.close()
            if request["op"] == "send":
                return dict(error="Couldn’t confirm delivery. Check Sent before trying again.")
            return dict(error="Couldn’t complete the request. Refresh and try again.")
        except Exception:
            # Exceptions from parsers and servers can contain private message text.
            return dict(error="Couldn’t complete this action. Try refreshing star/MAIL.")


class Panel:
    def __init__(self, worker):
        self.worker = worker
        self.icons = avatars.Soup.Session(timeout=6, max_conns_per_host=4)
        self.queue = queue.Queue()
        self.latest_read = None
        self.window = Gtk.Window(title="star/MAIL")
        self.window.set_icon_name("starmail")
        self.window.set_default_size(1040, 840)
        self.window.set_decorated(False)
        self.window.connect("destroy", Gtk.main_quit)
        manager = WebKit.UserContentManager()
        manager.register_script_message_handler_in_world("mail", WORLD)
        manager.connect("script-message-received::mail", self.receive)
        manager.add_script(WebKit.UserScript.new_for_world(
            (ROOT / "panel.js").read_text(), WebKit.UserContentInjectedFrames.TOP_FRAME,
            WebKit.UserScriptInjectionTime.END, WORLD, [SHELL + "*"], None))
        context = WebKit.WebContext.new_ephemeral()
        context.get_cookie_manager().set_accept_policy(WebKit.CookieAcceptPolicy.NEVER)
        self.view = WebKit.WebView(web_context=context, user_content_manager=manager)
        self.view.set_background_color(Gdk.RGBA(0.09, 0.10, 0.11, 1))
        self.view.connect("decide-policy", self.policy)
        self.view.connect("permission-request", self.deny_permission)
        self.view.connect("context-menu", lambda *_: True)
        self.view.connect("key-press-event", self.key_press)
        self.view.connect("button-press-event", self.mouse_navigation)
        self.view.connect("button-release-event", self.mouse_navigation)
        self.window.add(self.view)
        threading.Thread(target=self.work, daemon=True).start()
        shell = (ROOT / "panel.html").read_text().replace("/* panel.css */", (ROOT / "panel.css").read_text())
        self.view.load_html(shell, SHELL)
        self.window.show_all()

    def key_press(self, view, event):
        if event.keyval == Gdk.KEY_Escape:
            view.evaluate_javascript("window.escapeFromEmail?.()", -1, WORLD, None, None, None)
        return False

    def mouse_navigation(self, view, event):
        # Handle buttons in GTK so the sandboxed HTML frame doesn't swallow
        # presses or navigate its own history.
        if event.button not in (8, 9):
            return False
        if event.type == Gdk.EventType.BUTTON_PRESS:
            direction = "back" if event.button == 8 else "forward"
            view.evaluate_javascript(f"window.navigateMail?.('{direction}')", -1, WORLD, None, None, None)
        return True

    def deny_permission(self, view, request):
        request.deny()
        return True

    def policy(self, view, decision, kind):
        if kind not in (WebKit.PolicyDecisionType.NAVIGATION_ACTION, WebKit.PolicyDecisionType.NEW_WINDOW_ACTION):
            return False
        action = decision.get_navigation_action()
        uri = action.get_request().get_uri()
        if uri in (SHELL, "about:srcdoc", "about:blank"):
            return False
        decision.ignore()
        if not action.is_user_gesture() or action.get_navigation_type() != WebKit.NavigationType.LINK_CLICKED:
            return True
        if uri.startswith(LINK):
            uri = unquote(uri[len(LINK):])
        try:
            target = urlsplit(uri)
            web = target.scheme in ("http", "https") and target.hostname
            if not (web or target.scheme == "mailto") or any(ord(c) < 32 for c in uri):
                return True
            if Gio.AppInfo.launch_default_for_uri(uri, None):
                return True
        except (GLib.Error, ValueError):
            pass
        view.evaluate_javascript("window.linkFailed?.()", -1, WORLD, None, None, None)
        return True

    def receive(self, manager, message):
        request = json.loads(message.get_js_value().to_string())
        if request["op"] == "logo":
            avatars.fetch_logo(self.icons, request["domain"], lambda image:
                               self.deliver(json.dumps(dict(id=request["id"], data=image)), None))
            return
        if request["op"] == "read":
            self.latest_read = request["id"]
        if request["op"] == "photo":
            # Never accept a local path from the web view.
            request["source"] = None
        if request["op"] == "save" or (request["op"] == "photo" and not request.get("reset")):
            if request["op"] == "photo":
                dialog = Gtk.FileChooserNative.new("Choose sender photo", self.window, Gtk.FileChooserAction.OPEN,
                                                   "Choose", "Cancel")
                images = Gtk.FileFilter()
                images.set_name("Photos (PNG, JPEG)")
                images.add_mime_type("image/png")
                images.add_mime_type("image/jpeg")
                dialog.add_filter(images)
            else:
                dialog = Gtk.FileChooserNative.new("Save attachment", self.window, Gtk.FileChooserAction.SAVE,
                                                   "Save", "Cancel")
                dialog.set_current_name(Path(request["name"]).name)
            if dialog.run() != Gtk.ResponseType.ACCEPT:
                dialog.destroy()
                self.deliver(json.dumps(dict(id=request["id"], data=dict(cancelled=True))), None)
                return
            request["source" if request["op"] == "photo" else "dest"] = dialog.get_filename()
            dialog.destroy()
        self.queue.put(request)

    def work(self):
        while True:
            request = self.queue.get()
            if request["op"] == "read" and request["id"] != self.latest_read:
                response = dict(error="Selection changed.")
            else:
                response = self.worker.execute(request)
            response["id"] = request["id"]
            count = response.get("data", {}).get("unread")
            GLib.idle_add(self.deliver, json.dumps(response), count)
            del request, response

    def deliver(self, payload, count):
        if count is not None:
            self.window.set_title(f"({count}) star/MAIL" if count else "star/MAIL")
        self.view.evaluate_javascript("window.deliver(" + payload + ")", -1, WORLD, None, None, None)


def run():
    GLib.set_prgname("starwm.dock.starmail")
    Gdk.set_program_class("starwm.dock.starmail")
    GLib.set_application_name("star/MAIL")
    panel = Panel(Worker())
    Gtk.main()
