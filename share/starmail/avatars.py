"""Local contact photos and domain-only organization icons for Mail."""
import base64
import hashlib
import re

import gi
gi.require_version("GdkPixbuf", "2.0")
gi.require_version("Soup", "3.0")
from gi.repository import GdkPixbuf, Gio, GLib, Soup

import gmail

# A shared mail provider's icon says nothing about the individual sender.
SHARED = frozenset("""
    gmail.com googlemail.com yahoo.com yahoo.co.uk ymail.com rocketmail.com
    hotmail.com outlook.com live.com msn.com icloud.com mac.com me.com aol.com
    proton.me protonmail.com pm.me fastmail.com fastmail.fm hey.com mail.com
    gmx.com gmx.net gmx.de tutanota.com tuta.com tuta.io zoho.com
    comcast.net att.net verizon.net sbcglobal.net hotmail.co.uk
    example.com example.net example.org
""".split())


def logo_domain(host):
    try:
        host = host.encode("idna").decode("ascii").lower()
        if len(host) > 253 or not all(re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", label)
                                      for label in host.split(".")):
            return None
        domain = Soup.tld_get_base_domain(host)
    except (GLib.Error, UnicodeError):
        return None
    return None if domain in SHARED else domain


def photo_path(library, address):
    key = hashlib.sha256(address.lower().encode()).hexdigest()
    return library.path.with_suffix(".avatars") / (key + ".png")


def png_uri(data):
    return "data:image/png;base64," + base64.b64encode(data).decode("ascii")


def sources(library, rows):
    result = {}
    for row in rows:
        address = row["address"]
        if address and address not in result:
            try:
                result[address] = png_uri(photo_path(library, address).read_bytes())
            except OSError:
                result[address] = logo_domain(address.rpartition("@")[2]) if "@" in address else None
    return result


def set_photo(library, address, source):
    path = photo_path(library, address)
    try:
        if source is None:
            path.unlink(missing_ok=True)
            return
        info, width, height = GdkPixbuf.Pixbuf.get_file_info(source)
        if not info or info.get_name() not in ("jpeg", "png") or not 0 < width * height <= 64_000_000:
            raise gmail.MailError("Choose a PNG or JPEG photo up to 64 megapixels.")
        bound = min(max(width, height), 192)
        photo = GdkPixbuf.Pixbuf.new_from_file_at_scale(source, bound, bound, True).apply_embedded_orientation()
        side = min(photo.get_width(), photo.get_height())
        photo = photo.new_subpixbuf((photo.get_width()-side)//2, (photo.get_height()-side)//2, side, side)
        if side > 96:
            photo = photo.scale_simple(96, 96, GdkPixbuf.InterpType.BILINEAR)
        path.parent.mkdir(parents=True, mode=0o700, exist_ok=True)
        thumbnail = photo.save_to_bufferv("png", [], [])[1]
        Gio.File.new_for_path(str(path)).replace_contents(thumbnail, None, False, Gio.FileCreateFlags.PRIVATE, None)
    except (GLib.Error, OSError) as exc:
        raise gmail.MailError("Couldn’t update this sender’s photo.") from exc


def fetch_logo(session, domain, done):
    # Only contact the icon proxy, never a host specified in untrusted mail.
    if not domain or logo_domain(domain) != domain:
        done(None)
        return
    url = ("https://t2.gstatic.com/faviconV2?client=SOCIAL&type=FAVICON"
           "&fallback_opts=TYPE,SIZE,URL&url=https://" + domain + "&size=64")
    message = Soup.Message.new("GET", url)
    message.add_flags(Soup.MessageFlags.NO_REDIRECT)

    def loaded(client, result):
        image = None
        try:
            data = client.send_and_read_finish(result).get_data()
            # Missing icons can be a generic globe returned with HTTP 404.
            if (message.get_status() == Soup.Status.OK and data and len(data) <= 65536
                    and data.startswith(b"\x89PNG\r\n\x1a\n")):
                image = png_uri(data)
        except GLib.Error:
            pass
        done(image)

    session.send_and_read_async(message, GLib.PRIORITY_LOW, None, loaded)
