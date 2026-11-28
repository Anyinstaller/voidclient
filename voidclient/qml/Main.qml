import QtQuick 2.15
import QtQuick.Layouts 2.15
import RinUI

FluentWindowBase {
    id: window
    visible: true
    title: Backend.appName
    titleEnabled: true
    width: 860
    height: 660
    minimumWidth: 760
    minimumHeight: 600

    property string phase: "language"
    property bool resultSuccess: false
    property string resultError: ""

    readonly property var translations: ({
        "zh_CN": {
            "languageTitle": "选择语言",
            "languageDescription": "请选择安装界面语言。",
            "languageLabel": "界面语言",
            "zh": "简体中文",
            "en": "English",
            "continue": "继续",
            "setupTitle": "安装设置",
            "setupDescription": "确认安装位置和快捷方式选项。",
            "installLocation": "安装位置",
            "installLocationHint": "应用将被安装到这个文件夹。",
            "browse": "浏览",
            "folderPickerTitle": "选择安装文件夹",
            "folderPickerHint": "浏览并选择现有文件夹。",
            "folderUp": "上一级",
            "folderRefresh": "刷新",
            "folderEmpty": "这里没有子文件夹。",
            "folderError": "无法读取此文件夹：",
            "folderSelect": "选择此文件夹",
            "folderCancel": "取消",
            "folderCurrent": "当前位置",
            "folderComputer": "此电脑",
            "startMenu": "创建开始菜单文件夹",
            "startMenuHint": "在当前用户的开始菜单中创建应用文件夹和快捷方式。",
            "desktopShortcut": "创建桌面快捷方式",
            "desktopShortcutHint": "在当前用户的桌面创建应用快捷方式。",
            "on": "开",
            "off": "关",
            "back": "返回",
            "install": "开始安装",
            "installingTitle": "正在安装",
            "installingDescription": "安装器正在准备文件，请稍候。",
            "stageUnknown": "正在处理",
            "resultSuccessTitle": "安装完成",
            "resultFailureTitle": "安装失败",
            "resultSuccessDescription": "应用已经成功安装。",
            "resultFailureDescription": "安装未能完成，请查看下方信息。",
            "finish": "完成",
            "emptyLocation": "请选择有效的安装位置。",
            "stages": {
                "validating": "正在校验安装参数",
                "preparing": "正在准备暂存目录",
                "extracting": "正在解压安装文件",
                "verifying": "正在校验安装内容",
                "committing": "正在提交安装目录",
                "creatingShortcuts": "正在创建快捷方式",
                "finishing": "正在完成安装"
            }
        },
        "en_US": {
            "languageTitle": "Choose language",
            "languageDescription": "Select the language used by the installer.",
            "languageLabel": "Interface language",
            "zh": "简体中文",
            "en": "English",
            "continue": "Continue",
            "setupTitle": "Installation setup",
            "setupDescription": "Confirm the install location and shortcut options.",
            "installLocation": "Install location",
            "installLocationHint": "The application will be installed into this folder.",
            "browse": "Browse",
            "folderPickerTitle": "Choose installation folder",
            "folderPickerHint": "Browse and select an existing folder.",
            "folderUp": "Up",
            "folderRefresh": "Refresh",
            "folderEmpty": "This folder has no subfolders.",
            "folderError": "Cannot read this folder:",
            "folderSelect": "Select this folder",
            "folderCancel": "Cancel",
            "folderCurrent": "Current location",
            "folderComputer": "This PC",
            "startMenu": "Create a Start Menu folder",
            "startMenuHint": "Create an application folder and shortcut in the current user's Start Menu.",
            "desktopShortcut": "Create a desktop shortcut",
            "desktopShortcutHint": "Create an application shortcut on the current user's desktop.",
            "on": "On",
            "off": "Off",
            "back": "Back",
            "install": "Install",
            "installingTitle": "Installing",
            "installingDescription": "The installer is preparing files. Please wait.",
            "stageUnknown": "Working",
            "resultSuccessTitle": "Installation complete",
            "resultFailureTitle": "Installation failed",
            "resultSuccessDescription": "The application was installed successfully.",
            "resultFailureDescription": "The installation could not be completed. See the details below.",
            "finish": "Finish",
            "emptyLocation": "Choose a valid install location.",
            "stages": {
                "validating": "Validating installation settings",
                "preparing": "Preparing staging storage",
                "extracting": "Extracting installation files",
                "verifying": "Verifying installed content",
                "committing": "Committing the install directory",
                "creatingShortcuts": "Creating shortcuts",
                "finishing": "Finishing installation"
            }
        }
    })
    readonly property var t: translations[Backend.language] || translations.en_US
    readonly property string stageLabel: t.stages[Backend.progressStage] || t.stageUnknown
    property bool emptyLocation: false
    property bool folderPickerOpen: false
    property string folderPath: ""
    property string folderParent: ""
    property var folderEntries: []
    property string folderError: ""

    function loadFolder(path) {
        const listing = Backend.listDirectories(path)
        window.folderPath = listing.path || ""
        window.folderParent = listing.parent || ""
        window.folderEntries = listing.entries || []
        window.folderError = listing.error || ""
    }

    function openFolderPicker() {
        window.loadFolder(installPath.text.trim())
        window.folderPickerOpen = true
    }

    function closeFolderPicker() {
        window.folderPickerOpen = false
    }

    function chooseCurrentFolder() {
        if (window.folderPath !== "")
            installPath.text = window.folderPath
        window.closeFolderPicker()
    }

    function beginInstall() {
        if (installPath.text.trim().length === 0) {
            window.emptyLocation = true
            return
        }
        window.emptyLocation = false
        window.resultError = ""
        window.phase = "installing"
        Backend.startInstall(installPath.text.trim(), startMenuSwitch.checked, desktopSwitch.checked)
    }

    Component.onCompleted: {
        if (Backend.themeMode !== "")
            Theme.setTheme(Backend.themeMode)
        if (Backend.backdropEffect !== "")
            Theme.setBackdropEffect(Backend.backdropEffect)
        if (Backend.hasFatalError) {
            window.resultSuccess = false
            window.resultError = Backend.fatalMessage
            window.phase = "result"
        }
    }

    onClosing: function(close) {
        if (Backend.canExit) {
            close.accepted = false
            Backend.requestExit()
        }
    }


    Item {
        anchors.fill: parent

        Connections {
            target: Backend
            function onInstallCompleted(success, error) {
                window.resultSuccess = success
                window.resultError = error
                window.phase = "result"
            }
            function onFatalError(message) {
                window.resultSuccess = false
                window.resultError = message
                window.phase = "result"
            }
        }

        Rectangle {
            anchors.fill: parent
            color: Backend.backgroundUrl === "" ? Backend.backgroundColor : (Theme.currentTheme.isDark ? "#CC000000" : "#CCFFFFFF")
        }

        Image {
            anchors.fill: parent
            visible: Backend.backgroundUrl !== ""
            source: Backend.backgroundUrl
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
        }

        Rectangle {
            anchors.fill: parent
            visible: Backend.backgroundUrl !== ""
            color: Theme.currentTheme.isDark ? "#66000000" : "#77FFFFFF"
        }

        StackLayout {
            anchors.fill: parent
            currentIndex: window.phase === "language" ? 0 : window.phase === "setup" ? 1 : window.phase === "installing" ? 2 : 3

            Item {
                ColumnLayout {
                    width: Math.min(parent.width - 80, 560)
                    anchors.centerIn: parent
                    spacing: 18

                    Item {
                        Layout.alignment: Qt.AlignHCenter
                        Layout.preferredWidth: 76
                        Layout.preferredHeight: 76

                        Image {
                            anchors.fill: parent
                            visible: Backend.iconUrl !== ""
                            source: Backend.iconUrl
                            sourceSize.width: 256
                            sourceSize.height: 256
                            fillMode: Image.PreserveAspectFit
                        }
                        Icon {
                            anchors.centerIn: parent
                            visible: Backend.iconUrl === ""
                            name: "ic_fluent_apps_20_filled"
                            size: 58
                        }
                    }

                    Text {
                        Layout.fillWidth: true
                        typography: Typography.Title
                        horizontalAlignment: Text.AlignHCenter
                        text: window.t.languageTitle
                    }

                    Text {
                        Layout.fillWidth: true
                        typography: Typography.Body
                        color: Theme.currentTheme.colors.textSecondaryColor
                        horizontalAlignment: Text.AlignHCenter
                        wrapMode: Text.WordWrap
                        text: window.t.languageDescription
                    }

                    ComboBox {
                        id: languageCombo
                        Layout.alignment: Qt.AlignHCenter
                        Layout.preferredWidth: 320
                        model: [window.t.zh, window.t.en]
                        Component.onCompleted: currentIndex = Backend.language === "zh_CN" ? 0 : 1
                        onActivated: Backend.setLanguage(currentIndex === 0 ? "zh_CN" : "en_US")
                    }

                    Button {
                        Layout.alignment: Qt.AlignHCenter
                        highlighted: true
                        text: window.t.continue
                        onClicked: window.phase = "setup"
                    }
                }
            }

            Item {
                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 38
                    spacing: 14

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 16

                        Item {
                            Layout.preferredWidth: 52
                            Layout.preferredHeight: 52

                            Image {
                                anchors.fill: parent
                                visible: Backend.iconUrl !== ""
                                source: Backend.iconUrl
                                sourceSize.width: 256
                                sourceSize.height: 256
                                fillMode: Image.PreserveAspectFit
                            }
                            Icon {
                                anchors.centerIn: parent
                                visible: Backend.iconUrl === ""
                                name: "ic_fluent_apps_20_filled"
                                size: 42
                            }
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            Text {
                                Layout.fillWidth: true
                                typography: Typography.Subtitle
                                text: Backend.appName
                                elide: Text.ElideRight
                            }
                            Text {
                                Layout.fillWidth: true
                                typography: Typography.Caption
                                color: Theme.currentTheme.colors.textSecondaryColor
                                text: window.t.setupDescription
                                wrapMode: Text.WordWrap
                            }
                        }
                    }

                    SettingCard {
                        Layout.fillWidth: true
                        title: window.t.installLocation
                        description: window.t.installLocationHint
                        icon.name: "ic_fluent_folder_20_regular"

                        RowLayout {
                            spacing: 8
                            TextField {
                                id: installPath
                                Layout.preferredWidth: 360
                                text: Backend.initialInstallLocation
                                placeholderText: window.t.installLocationHint
                                onTextChanged: window.emptyLocation = false
                            }
                            Button {
                                text: window.t.browse
                                onClicked: window.openFolderPicker()
                            }
                        }
                    }

                    SettingCard {
                        Layout.fillWidth: true
                        title: window.t.startMenu
                        description: window.t.startMenuHint
                        icon.name: "ic_fluent_apps_list_20_regular"

                        Switch {
                            id: startMenuSwitch
                            checked: Backend.defaultStartMenu
                            text: checked ? window.t.on : window.t.off
                        }
                    }

                    SettingCard {
                        Layout.fillWidth: true
                        title: window.t.desktopShortcut
                        description: window.t.desktopShortcutHint
                        icon.name: "ic_fluent_desktop_20_regular"

                        Switch {
                            id: desktopSwitch
                            checked: Backend.defaultDesktopShortcut
                            text: checked ? window.t.on : window.t.off
                        }
                    }

                    Text {
                        Layout.fillWidth: true
                        visible: window.emptyLocation
                        typography: Typography.Caption
                        color: Theme.currentTheme.colors.systemCriticalColor
                        text: window.t.emptyLocation
                    }

                    Item { Layout.fillHeight: true }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8
                        Item { Layout.fillWidth: true }
                        Button {
                            text: window.t.back
                            icon.name: "ic_fluent_arrow_left_20_regular"
                            onClicked: window.phase = "language"
                        }
                        Button {
                            highlighted: true
                            enabled: Backend.connected
                            text: window.t.install
                            icon.name: "ic_fluent_arrow_download_20_regular"
                            onClicked: window.beginInstall()
                        }
                    }
                }
            }

            Item {
                ColumnLayout {
                    width: Math.min(parent.width - 100, 620)
                    anchors.centerIn: parent
                    spacing: 18

                    Icon {
                        Layout.alignment: Qt.AlignHCenter
                        name: "ic_fluent_arrow_download_20_regular"
                        size: 58
                    }
                    Text {
                        Layout.fillWidth: true
                        typography: Typography.Title
                        horizontalAlignment: Text.AlignHCenter
                        text: window.t.installingTitle
                    }
                    Text {
                        Layout.fillWidth: true
                        typography: Typography.Body
                        color: Theme.currentTheme.colors.textSecondaryColor
                        horizontalAlignment: Text.AlignHCenter
                        text: window.t.installingDescription
                        wrapMode: Text.WordWrap
                    }

                    Frame {
                        Layout.fillWidth: true
                        implicitHeight: 126

                        ColumnLayout {
                            anchors.fill: parent
                            anchors.margins: 18
                            spacing: 12

                            RowLayout {
                                Layout.fillWidth: true
                                Text {
                                    Layout.fillWidth: true
                                    typography: Typography.Body
                                    text: window.stageLabel
                                }
                                Text {
                                    typography: Typography.Body
                                    color: Theme.currentTheme.colors.textSecondaryColor
                                    text: Backend.progressPercent < 0 ? "…" : Backend.progressPercent + "%"
                                }
                            }

                            ProgressBar {
                                Layout.fillWidth: true
                                implicitHeight: 8
                                from: 0
                                to: 100
                                indeterminate: Backend.progressPercent < 0
                                value: Backend.progressPercent < 0 ? 0 : Backend.progressPercent
                            }

                            Text {
                                Layout.fillWidth: true
                                typography: Typography.Caption
                                color: Theme.currentTheme.colors.textSecondaryColor
                                text: Backend.appName
                                elide: Text.ElideRight
                            }
                        }
                    }
                }
            }

            Item {
                ColumnLayout {
                    width: Math.min(parent.width - 100, 600)
                    anchors.centerIn: parent
                    spacing: 18

                    Icon {
                        Layout.alignment: Qt.AlignHCenter
                        name: window.resultSuccess ? "ic_fluent_checkmark_circle_20_filled" : "ic_fluent_error_circle_20_filled"
                        size: 64
                        color: window.resultSuccess ? Theme.currentTheme.colors.systemSuccessColor : Theme.currentTheme.colors.systemCriticalColor
                    }
                    Text {
                        Layout.fillWidth: true
                        typography: Typography.Title
                        horizontalAlignment: Text.AlignHCenter
                        text: window.resultSuccess ? window.t.resultSuccessTitle : window.t.resultFailureTitle
                    }
                    Text {
                        Layout.fillWidth: true
                        typography: Typography.Body
                        horizontalAlignment: Text.AlignHCenter
                        color: Theme.currentTheme.colors.textSecondaryColor
                        wrapMode: Text.WordWrap
                        text: window.resultSuccess ? window.t.resultSuccessDescription : (window.resultError || window.t.resultFailureDescription)
                    }
                    Button {
                        Layout.alignment: Qt.AlignHCenter
                        highlighted: true
                        enabled: Backend.canExit
                        text: window.t.finish
                        onClicked: Backend.requestExit()
                    }
                }
            }
        }
    }
    Rectangle {
        id: folderPickerOverlay
        anchors.fill: parent
        z: 100
        visible: window.folderPickerOpen
        color: "#99000000"

        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.AllButtons
            onWheel: function(wheel) { wheel.accepted = true }
        }

        Frame {
            anchors.centerIn: parent
            width: Math.min(parent.width - 100, 680)
            height: Math.min(parent.height - 100, 520)

            Rectangle {
                anchors.fill: parent
                radius: 8
                color: Theme.currentTheme.isDark ? "#F2242424" : "#F7FFFFFF"
            }

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 20
                spacing: 12

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12
                    Icon {
                        name: "ic_fluent_folder_20_regular"
                        size: 28
                    }
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Text {
                            Layout.fillWidth: true
                            typography: Typography.Subtitle
                            text: window.t.folderPickerTitle
                        }
                        Text {
                            Layout.fillWidth: true
                            typography: Typography.Caption
                            color: Theme.currentTheme.colors.textSecondaryColor
                            text: window.t.folderPickerHint
                        }
                    }
                }

                Text {
                    Layout.fillWidth: true
                    typography: Typography.Caption
                    color: Theme.currentTheme.colors.textSecondaryColor
                    text: window.t.folderCurrent
                }
                Text {
                    Layout.fillWidth: true
                    typography: Typography.Body
                    text: window.folderPath === "" ? window.t.folderComputer : window.folderPath
                    elide: Text.ElideMiddle
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    Button {
                        text: window.t.folderUp
                        enabled: window.folderPath !== ""
                        onClicked: window.loadFolder(window.folderParent)
                    }
                    Button {
                        text: window.t.folderRefresh
                        enabled: window.folderPath !== ""
                        onClicked: window.loadFolder(window.folderPath)
                    }
                    Item { Layout.fillWidth: true }
                }

                Frame {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true

                    ListView {
                        id: folderList
                        anchors.fill: parent
                        anchors.margins: 8
                        clip: true
                        spacing: 2
                        boundsBehavior: Flickable.StopAtBounds
                        model: window.folderEntries

                        delegate: Rectangle {
                            id: folderRow
                            width: ListView.view.width
                            height: 42
                            radius: 6
                            color: folderMouse.containsMouse
                                ? (Theme.currentTheme.isDark ? "#22FFFFFF" : "#12000000")
                                : "transparent"

                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 10
                                anchors.rightMargin: 10
                                spacing: 10
                                Icon {
                                    name: "ic_fluent_folder_20_regular"
                                    size: 20
                                }
                                Text {
                                    Layout.fillWidth: true
                                    typography: Typography.Body
                                    text: modelData.name
                                    elide: Text.ElideMiddle
                                }
                                Text {
                                    typography: Typography.Body
                                    color: Theme.currentTheme.colors.textSecondaryColor
                                    text: "›"
                                }
                            }

                            MouseArea {
                                id: folderMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: window.loadFolder(modelData.path)
                            }
                        }
                    }

                    Text {
                        anchors.centerIn: parent
                        visible: window.folderEntries.length === 0
                        typography: Typography.Body
                        color: Theme.currentTheme.colors.textSecondaryColor
                        text: window.t.folderEmpty
                    }
                }

                Text {
                    Layout.fillWidth: true
                    visible: window.folderError !== ""
                    typography: Typography.Caption
                    color: Theme.currentTheme.colors.systemCriticalColor
                    text: window.t.folderError + " " + window.folderError
                    wrapMode: Text.WordWrap
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    Item { Layout.fillWidth: true }
                    Button {
                        text: window.t.folderCancel
                        onClicked: window.closeFolderPicker()
                    }
                    Button {
                        highlighted: true
                        enabled: window.folderPath !== ""
                        text: window.t.folderSelect
                        onClicked: window.chooseCurrentFolder()
                    }
                }
            }
        }
    }
}
