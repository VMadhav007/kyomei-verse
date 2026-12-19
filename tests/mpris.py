"""Run under dbus-run-session with the Rust test binary as the first argument."""
import subprocess
import sys
import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

DBusGMainLoop(set_as_default=True)
PLAYER = "org.mpris.MediaPlayer2.Player"
bus = dbus.SessionBus()
name = dbus.service.BusName("org.mpris.MediaPlayer2.KyomeiFixture", bus)
loop = GLib.MainLoop()


class Player(dbus.service.Object):
    status = "Playing"
    index = 1
    position = 2400000

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        assert interface == PLAYER
        return dict(
            PlaybackStatus=self.status, Rate=1.0, Position=dbus.Int64(self.position),
            CanControl=True, CanPause=True, CanPlay=True, CanGoPrevious=True,
            CanGoNext=True, CanSeek=True,
            Metadata=dbus.Dictionary({
                "xesam:title": f"Song {self.index}",
                "xesam:artist": dbus.Array(["Artist", "Guest"], signature="s"),
                "xesam:album": "Album",
                "mpris:trackid": (dbus.ObjectPath if self.index == 1 else dbus.String)(f"/track/{self.index}"),
                "mpris:length": dbus.Int64(180000000),
            }, signature="sv"),
        )

    @dbus.service.method(PLAYER)
    def PlayPause(self):
        self.status = "Paused" if self.status == "Playing" else "Playing"

    @dbus.service.method(PLAYER)
    def Play(self):
        self.status = "Playing"

    @dbus.service.method(PLAYER)
    def Pause(self):
        self.status = "Paused"

    @dbus.service.method(PLAYER)
    def Next(self):
        self.index += 1

    @dbus.service.method(PLAYER)
    def Previous(self):
        self.index -= 1

    @dbus.service.method(PLAYER, in_signature="ox")
    def SetPosition(self, track, position):
        assert track == f"/track/{self.index}"
        self.position = position


player = Player(name, "/org/mpris/MediaPlayer2")
proc = subprocess.Popen([sys.argv[1], "--ignored", "--exact", "bridge::mpris::fixture_controls"])


def finished():
    if proc.poll() is None:
        return True
    loop.quit()
    return False


GLib.timeout_add(50, finished)
loop.run()
sys.exit(proc.returncode)
