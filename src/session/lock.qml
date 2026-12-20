import QtQuick
import Quickshell
import Quickshell.Wayland
import Quickshell.Services.Pam

ShellRoot {
    id: root
    property string status: "Enter your password"
    PamContext {
        id: auth
        config: "omarchy-lock-password"
        onCompleted: result => {
            if (result === PamResult.Success) {
                guard.locked = false
                quitTimer.start()
            } else {
                root.status = "Authentication failed. Try again"
            }
        }
        onError: root.status = "Authentication unavailable"
    }
    Timer { id: quitTimer; interval: 300; onTriggered: Qt.quit() }
    WlSessionLock {
        id: guard
        locked: true
        WlSessionLockSurface {
            Rectangle {
                anchors.fill: parent
                color: "#15191e"
                Column {
                    anchors.centerIn: parent
                    spacing: 18
                    Text { text: "STAR / WM"; color: "#9ccae2"; font.pixelSize: 25; font.letterSpacing: 4 }
                    Text { text: root.status; color: "#e0e4ea"; font.pixelSize: 16 }
                    Rectangle {
                        color: "#242c34"; radius: 6; width: 320; height: 44
                        TextInput {
                            id: password
                            anchors.fill: parent; anchors.margins: 10
                            color: "#e0e4ea"; font.pixelSize: 18
                            focus: true; echoMode: TextInput.Password
                            maximumLength: 512
                            enabled: guard.secure && !auth.active
                            onEnabledChanged: if (enabled) forceActiveFocus()
                            onAccepted: {
                                if (!text.length || !guard.secure || auth.active) return
                                root.status = "Checking password…"
                                if (!auth.start()) root.status = "Authentication unavailable"
                            }
                            Connections {
                                target: auth
                                function onPamMessage() {
                                    if (auth.responseRequired && password.text.length) {
                                        auth.respond(password.text)
                                        password.clear()
                                    }
                                }
                                function onCompleted() { password.clear() }
                            }
                        }
                    }
                }
            }
        }
    }
}
