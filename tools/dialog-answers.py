#!/usr/bin/env python3
"""A file dialog that answers by itself, for tools/capture-sandbox.sh.

It is the desktop's side of the file chooser portal (org.freedesktop.impl.portal.FileChooser) on
the sandbox's own session bus: xdg-desktop-portal hands it every request for a file dialog, and
instead of showing one it answers with what $SANDBOX/dialog says at that moment:

    cancel              the dialog was dismissed
    closed              the dialog's window was closed (the portal's "ended some other way")
    /a/path             this file or folder was chosen (several lines: several files)
    after 2             as the first line: answer two seconds later, as a person would

Every request is noted in $SANDBOX/dialog.log – what was asked for, and what was answered.
Needs python-dbus and PyGObject.
"""
import os
import time
import urllib.parse

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

SANDBOX = os.environ["SANDBOX"]
NAME = "org.freedesktop.impl.portal.desktop.multicorder_test"
INTERFACE = "org.freedesktop.impl.portal.FileChooser"


def text(value):
    """A path option of the portal: bytes with a zero at the end."""
    if isinstance(value, (dbus.Array, dbus.ByteArray, bytes)):
        return bytes(bytearray(int(b) for b in value)).rstrip(b"\0").decode(errors="replace")
    return str(value)


class FileChooser(dbus.service.Object):
    def answer(self, kind, title, options, reply):
        try:
            lines = [line.strip() for line in open(os.path.join(SANDBOX, "dialog")).read().splitlines() if line.strip()]
        except OSError:
            lines = []
        delay = 0.0
        if lines and lines[0].startswith("after "):
            delay = float(lines[0].split()[1])
            lines = lines[1:]
        asked = "%s | %s | folder %s | several %s | from %s | name %s | filters %s" % (
            kind,
            title,
            bool(options.get("directory", False)),
            bool(options.get("multiple", False)),
            text(options["current_folder"]) if "current_folder" in options else "-",
            str(options["current_name"]) if "current_name" in options else "-",
            ", ".join(str(f[0]) for f in options.get("filters", [])) or "-",
        )
        cancelled = not lines or lines[0] in ("cancel", "closed")
        with open(os.path.join(SANDBOX, "dialog.log"), "a") as log:
            log.write("%s %s -> %s\n" % (time.strftime("%T"), asked, (lines[0] if lines else "cancel") if cancelled else "; ".join(lines)))

        def send():
            if cancelled:
                reply(dbus.UInt32(2 if lines and lines[0] == "closed" else 1), dbus.Dictionary({}, signature="sv"))
            else:
                uris = dbus.Array(["file://" + urllib.parse.quote(path) for path in lines], signature="s")
                reply(dbus.UInt32(0), dbus.Dictionary({"uris": uris}, signature="sv"))
            return False

        GLib.timeout_add(int(delay * 1000), send)

    @dbus.service.method(INTERFACE, in_signature="osssa{sv}", out_signature="ua{sv}", async_callbacks=("reply", "error"))
    def OpenFile(self, handle, app_id, parent_window, title, options, reply, error):
        self.answer("open", title, options, reply)

    @dbus.service.method(INTERFACE, in_signature="osssa{sv}", out_signature="ua{sv}", async_callbacks=("reply", "error"))
    def SaveFile(self, handle, app_id, parent_window, title, options, reply, error):
        self.answer("save", title, options, reply)


dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
name = dbus.service.BusName(NAME, bus)
chooser = FileChooser(bus, "/org/freedesktop/portal/desktop")
GLib.MainLoop().run()
