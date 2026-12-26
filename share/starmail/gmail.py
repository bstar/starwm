"""Gmail transport. Only the worker owns the account and the TLS connections."""
import base64
import email.policy
from email.message import EmailMessage
from email.parser import BytesParser
from email.utils import getaddresses, parseaddr, parsedate_to_datetime, make_msgid, formatdate
import hashlib
import imaplib
import json
import os
from pathlib import Path
import re
import smtplib
import ssl


class MailError(Exception):
    """Safe to display in the panel."""


def state_dir():
    return Path(os.getenv("XDG_DATA_HOME") or Path.home() / ".local/share") / "starmail"


def saved_account():
    """Prefer a Mail login. Fall back to the existing Gmail account in Tortuga."""
    account = state_dir() / "account"
    if account.is_file():
        return account.read_text().strip(), "starmail"
    config = Path(os.getenv("XDG_CONFIG_HOME") or Path.home() / ".config")
    source = Path(os.getenv("TORTUGA_MAIL_CONFIG") or config / "tortuga-mail") / "account"
    if source.is_file():
        fields = dict(tuple(s.strip() for s in line.split("=", 1))
                      for line in source.read_text().splitlines() if "=" in line and not line.startswith("#"))
        if fields.get("imap", "imap.gmail.com:993") == "imap.gmail.com:993":
            return fields.get("address", ""), "tortuga-mail"
    return "", "starmail"


def keyring(address, service, password=None):
    import gi
    gi.require_version("Secret", "1")
    from gi.repository import Secret
    schema = Secret.Schema.new("org.playtronics.Mail", Secret.SchemaFlags.DONT_MATCH_NAME, {
        k: Secret.SchemaAttributeType.STRING for k in ("service", "account")})
    attrs = {"service": service, "account": address}
    if password is None:
        return Secret.password_lookup_sync(schema, attrs, None)
    return Secret.password_store_sync(schema, attrs, Secret.COLLECTION_DEFAULT,
                                     "Playtronics Mail · Gmail", password, None)


def connect(address, password):
    if not address or not password:
        raise MailError("Connect Gmail to start reading.")
    conn = imaplib.IMAP4_SSL("imap.gmail.com", 993, ssl_context=ssl.create_default_context(), timeout=18)
    try:
        conn.login(address, password)
        return conn
    except Exception:
        conn.shutdown()
        raise


def check():
    address, service = saved_account()
    with connect(address, keyring(address, service) if address else None) as client:
        ok, _ = client.select("INBOX", readonly=True)
        if ok != "OK":
            raise MailError("Could not open Inbox.")
        print("Gmail connected. Read-only Inbox available.")


def text(value):
    return " ".join(str(value or "").split())


def bucket(message):
    subject = text(message["Subject"])
    if re.search(r"\b(receipt|invoice|statement|order (?:#|confirmation)|payment|shipped|delivery|delivered|reservation|tracking|your order|verification code|purchase|boarding pass)\b", subject, re.I):
        return "paper"
    if message["List-ID"] or message["List-Unsubscribe"] or text(message["Precedence"]).lower() in ("list", "bulk"):
        return "feed"
    return "imbox"


def number(meta, tag):
    m = re.search(rb"\b" + tag + rb" (\d+)", meta)
    if not m:
        raise MailError("Incomplete Gmail response. Refresh to try again.")
    return m[1].decode("ascii")


def mailbox_name(token):
    """IMAP names are quoted strings or atoms, encoded in modified UTF-7."""
    raw = token.decode("ascii")
    if raw.startswith('"') and raw.endswith('"'):
        raw = re.sub(r'\\(["\\])', r'\1', raw[1:-1])

    def decode(match):
        data = match[1].replace(",", "/")
        if not data:
            return "&"
        try:
            return base64.b64decode(data + "=" * (-len(data) % 4)).decode("utf-16-be")
        except ValueError:
            return match[0]

    return re.sub(r"&([A-Za-z0-9+,]*)-", decode, raw)


# A quoted label can contain spaces, escaped quotes and closing parentheses.
LABELS = re.compile(rb'X-GM-LABELS \(((?:[^()"]|"(?:\\.|[^"\\])*")*)\)')
LABEL = re.compile(rb'"(?:\\.|[^"\\])*"|[^\s"]+')


def sender_face(message):
    # Face is a folded base64 PNG, never a URL. Limit both size and dimensions.
    value = message.get("Face")
    if not value or len(value) > 4096:
        return None
    encoded = "".join(value.split())
    try:
        data = base64.b64decode(encoded, validate=True)
    except ValueError:
        return None
    if (data.startswith(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR")
            and 0 < int.from_bytes(data[16:20]) <= 48 and 0 < int.from_bytes(data[20:24]) <= 48):
        return "data:image/png;base64," + encoded
    return None


def header(meta, message):
    labels = []
    found = LABELS.search(meta)
    if found:
        for token in LABEL.findall(found[1]):
            name = mailbox_name(token)
            if name == "\\Important":
                labels.append("Important")
            elif not name.startswith("\\"):
                labels.append(name)
        meta = meta[:found.start()] + meta[found.end():]
    name, address = parseaddr(text(message["From"]))
    try:
        stamp = int(parsedate_to_datetime(text(message["Date"])).timestamp())
    except (TypeError, ValueError, OverflowError, OSError):
        stamp = 0
    return dict(id=number(meta, b"X-GM-MSGID"), thread=number(meta, b"X-GM-THRID"),
                name=name or address or "Unknown sender", address=address.lower(),
                recipient=text(message["To"])[:420], subject=text(message["Subject"]) or "(No subject)",
                date=stamp, unread=b"\\Seen" not in meta, starred=b"\\Flagged" in meta,
                labels=labels, face=sender_face(message), bucket=bucket(message), size=int(number(meta, b"RFC822.SIZE")))


def reply_recipients(message, account):
    def key(address):
        local, _, domain = address.casefold().rpartition("@")
        if domain in ("gmail.com", "googlemail.com"):
            return local.split("+", 1)[0].replace(".", "") + "@gmail.com"
        return address.casefold()

    seen = {key(account)}

    def collect(header):
        addresses = []
        for field in message.get_all(header, []):
            for item in field.addresses:
                address = item.addr_spec
                if item.username and item.domain and key(address) not in seen:
                    addresses.append(address)
                    seen.add(key(address))
        return addresses

    sender = collect("Reply-To") if message.get("Reply-To") else collect("From")
    others = collect("To")
    copies = collect("Cc")
    if not sender and not others and copies:
        others.append(copies.pop(0))
    return dict(replyTo=", ".join(sender or others), replyAllTo=", ".join(sender + others),
                replyAllCc=", ".join(copies))


def quoted(value):
    if re.search(r"[\r\n\x00]", value):
        raise MailError("Enter a single line of search text.")
    return '"' + value.replace('\\', '\\\\').replace('"', '\\"') + '"'


def success(result):
    status, data = result
    if status != "OK":
        raise MailError("Gmail could not complete this request.")
    return data


def parse_headers(data):
    rows = []
    for chunk in data:
        if isinstance(chunk, tuple):
            meta, body = chunk
            msg = BytesParser(policy=email.policy.default).parsebytes(body, headersonly=True)
            rows.append(header(meta, msg))
    return rows


def file_parts(message):
    for part in message.walk():
        if part.is_multipart():
            continue
        if part.get_content_disposition() == "attachment" or (part.get_filename() and not part.get("Content-ID")):
            yield part


def content(message):
    html_part = message.get_body(preferencelist=("html",))
    plain_part = message.get_body(preferencelist=("plain",))

    def decode(part):
        if part is None:
            return ""
        try:
            return part.get_content()
        except (LookupError, UnicodeError, ValueError, KeyError):
            return (part.get_payload(decode=True) or b"").decode("utf-8", "replace")

    markup = decode(html_part)
    plain = decode(plain_part)
    images = {}
    if markup:
        for part in message.walk():
            ids = [text(part[field]).strip("<>") for field in
                   ("Content-ID", "X-Attachment-Id", "Content-Location")]
            mime = part.get_content_type()
            if any(ids) and mime in {"image/jpeg", "image/png", "image/gif", "image/webp", "image/avif"}:
                raw = part.get_payload(decode=True) or b""
                if raw:
                    image = "data:" + mime + ";base64," + base64.b64encode(raw).decode()
                    for cid in filter(None, ids):
                        images[cid] = image
    return dict(html=markup, plain=plain, images=images,
                files=[text(p.get_filename()) or "Attachment" for p in file_parts(message)])


class Library:
    """Account-local sender rules and queue membership. Never cache email bodies."""
    def __init__(self, address, root=None):
        self.path = (root or state_dir()) / (hashlib.sha256(address.lower().encode()).hexdigest()[:24] + ".json")
        try:
            self.data = json.loads(self.path.read_text())
        except (OSError, ValueError):
            self.data = {"senders": {}, "later": [], "aside": [], "screen": False}

    def save(self):
        self.path.parent.mkdir(exist_ok=True, mode=0o700, parents=True)
        temp = self.path.with_suffix("." + str(os.getpid()) + ".tmp")
        temp.write_text(json.dumps(self.data))
        temp.chmod(0o600)
        temp.replace(self.path)

    def apply(self, rows, learn=False):
        changed = False
        for row in rows:
            address = row["address"]
            rules = self.data["senders"]
            if learn and address not in rules:
                rules[address] = "screen" if self.data["screen"] else "auto"
                changed = True
            rule = rules.get(address, "auto")
            row["route"] = row["bucket"] if rule == "auto" else rule
            row["later"] = row["thread"] in self.data["later"]
            row["aside"] = row["thread"] in self.data["aside"]
        if changed:
            self.save()
        return rows

    def edit(self, action, row, value):
        if action in ("later", "aside"):
            ids = self.data[action]
            key = row["thread"]
            if key in ids:
                ids.remove(key)
            if value:
                ids.insert(0, key)
        elif action == "route" and value in ("auto", "imbox", "feed", "paper", "quiet", "screen"):
            self.data["senders"][row["address"]] = value
        elif action in ("screen", "images"):
            self.data[action] = bool(value)
        else:
            raise MailError("Unknown sorting action.")
        self.save()


class Gmail:
    def __init__(self, address, password):
        self.address, self.password = address, password
        self.client = None
        self.library = Library(address)
        self.all_mail = '"[Gmail]/All Mail"'
        self.labels = {}
        self.opened = None
        self.known = {}

    def close(self):
        if self.client:
            try:
                self.client.logout()
            except (imaplib.IMAP4.error, OSError):
                pass
        self.client = None

    def login(self):
        self.close()
        self.client = connect(self.address, self.password)
        self.load_labels()

    def load_labels(self):
        labels = {}
        for line in success(self.client.list()):
            if not isinstance(line, bytes):
                continue
            entry = re.match(rb'\(([^)]*)\) (?:".*?"|NIL) (.*)', line)
            if not entry:
                continue
            flags = set(entry[1].lower().split())
            raw = entry[2].decode("ascii")
            name = mailbox_name(entry[2])
            if b"\\all" in flags:
                self.all_mail = raw
            elif b"\\important" in flags:
                labels["Important"] = raw
            elif name.upper() != "INBOX" and not flags.intersection({
                    b"\\noselect", b"\\drafts", b"\\junk", b"\\flagged", b"\\sent", b"\\trash"}):
                labels[name] = raw
        self.labels = labels

    def select(self, mailbox, writable=False, label=None):
        if not self.client:
            self.login()
        name = self.all_mail if mailbox == "all" else "INBOX"
        if mailbox == "label":
            if label not in self.labels:
                self.load_labels()
            if label not in self.labels:
                raise MailError("This Gmail label is no longer available.")
            name = self.labels[label]
        total = success(self.client.select(name, readonly=not writable))
        return int(total[0])

    def search(self, kind, query):
        return (success(self.client.uid("SEARCH", None, kind, query))[0] or b"").split()

    def headers(self, ids, sequence=False):
        if not ids:
            return []
        fields = "(UID X-GM-MSGID X-GM-THRID RFC822.SIZE FLAGS X-GM-LABELS BODY.PEEK[HEADER.FIELDS (FROM TO SUBJECT DATE LIST-ID LIST-UNSUBSCRIBE PRECEDENCE FACE)])"
        data = self.client.fetch(ids, fields) if sequence else self.client.uid("FETCH", b",".join(ids), fields)
        rows = parse_headers(success(data))
        self.known.update((r["id"], r) for r in rows)
        return rows

    def listing(self, box="inbox", query="", limit=80, offset=0):
        folders = ("inbox", "all", "label")
        total = self.select(box if box in folders else "all", label=query)
        if box in folders:
            end = total - offset
            rows = self.headers(f"{max(1, end-limit+1)}:{end}", True) if end > 0 else []
            if box == "label":
                # Gmail can omit the selected label in its own mailbox.
                for row in rows:
                    if query not in row["labels"]:
                        row["labels"].append(query)
        elif box in ("later", "aside"):
            keys = self.library.data[box]
            missing = set(keys[offset:offset + limit])
            rows = []
            for row in sorted(list(self.known.values()), key=lambda r: -r["date"]):
                if row["thread"] in missing:
                    rows.append(row)
                    missing.remove(row["thread"])
            for key in missing:
                if key.isdigit():
                    rows.extend(self.headers(self.search("X-GM-THRID", key)[-1:]))
            total = len(keys)
        else:
            if box == "search" and query.strip():
                raw = query.strip()[:500]
            elif box in ("sent", "starred", "drafts"):
                raw = {"sent": "in:sent", "starred": "is:starred", "drafts": "in:drafts"}[box]
            else:
                raise MailError("Enter a Gmail search.")
            if raw.isascii():
                ids = self.search("X-GM-RAW", quoted(raw))
            else:
                self.client.literal = raw.encode("utf-8")
                ids = self.search("X-GM-RAW", None)
            total = len(ids)
            end = max(0, total - offset)
            rows = self.headers(ids[max(0, end-limit):end])
        rows.sort(key=lambda row: row["date"], reverse=True)
        return self.library.apply(rows, learn=box == "inbox"), total > offset + limit

    def unread(self):
        data = success(self.client.status("INBOX", "(UNSEEN)"))
        return int(number(data[0], b"UNSEEN"))

    def locate(self, mid, writable=False):
        if mid not in self.known:
            raise MailError("Refresh the message list first.")
        self.select("all", writable)
        ids = self.search("X-GM-MSGID", mid)
        if not ids:
            raise MailError("This message is no longer in All Mail.")
        return ids[-1]

    def read(self, mid):
        row = self.known[mid]
        if row["size"] > 40_000_000:
            raise MailError("Open this large message in Gmail.")
        uid = self.locate(mid)
        records = success(self.client.uid("FETCH", uid, "(BODY.PEEK[])"))
        raw = next((r[1] for r in records if isinstance(r, tuple)), None)
        if raw is None:
            raise MailError("Gmail could not load this message.")
        msg = BytesParser(policy=email.policy.default).parsebytes(raw)
        self.opened = (mid, msg)
        thread = self.search("X-GM-THRID", row["thread"])
        rows = self.headers(thread[-40:]) if len(thread) > 1 else [row]
        rows.sort(key=lambda r: r["date"])
        return dict(body=content(msg), conversation=self.library.apply(rows),
                    **reply_recipients(msg, self.address))

    def save_part(self, mid, index, dest):
        if not self.opened or self.opened[0] != mid:
            raise MailError("Reopen the message to download this attachment.")
        part = list(file_parts(self.opened[1]))[index]
        with open(dest, "xb") as out:
            out.write(part.get_payload(decode=True) or b"")

    def flag(self, mid, action, enabled):
        uid = self.locate(mid, True)
        if action == "archive":
            success(self.client.uid("STORE", uid, "-X-GM-LABELS", "(\\Inbox)"))
        elif action in ("unread", "starred"):
            add = enabled if action == "starred" else not enabled
            flag = "(\\Flagged)" if action == "starred" else "(\\Seen)"
            success(self.client.uid("STORE", uid, ("+" if add else "-") + "FLAGS.SILENT", flag))
            self.known[mid][action] = enabled

    def send(self, to, subject, body, reply, cc=""):
        if not body.strip() or not to.strip() or any(c in to + cc + subject for c in "\r\n"):
            raise MailError("Check the recipient, subject and message.")
        addresses = getaddresses([to, cc] if cc.strip() else [to])
        if not addresses or any(not re.fullmatch(r"[^\s@]+@[^\s@]+", a) for _, a in addresses):
            raise MailError("Check the recipient address.")
        msg = EmailMessage()
        msg["From"] = self.address
        msg["To"] = to
        if cc.strip():
            msg["Cc"] = cc
        msg["Subject"] = subject
        msg["Date"] = formatdate(localtime=True)
        msg["Message-ID"] = make_msgid()
        if reply and self.opened and reply == self.opened[0]:
            parent = self.opened[1]
            if parent["Message-ID"]:
                msg["In-Reply-To"] = text(parent["Message-ID"])
                msg["References"] = text(parent["References"]) + " " + text(parent["Message-ID"])
        msg.set_content(body)
        with smtplib.SMTP_SSL("smtp.gmail.com", 465, context=ssl.create_default_context(), timeout=25) as smtp:
            smtp.login(self.address, self.password)
            if smtp.send_message(msg):
                raise MailError("Some recipients were declined. Check Sent before trying again.")
