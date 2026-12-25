//! The icon names of the desktop app (Codicons and Lucide) and the drawings that this app carries.
use gpui_kit::assets::IconName;

gpui_kit::assets::icon_assets!(pub PluginIcons, [
    Activity, ArrowDown, ArrowLeftRight, ArrowRight, ArrowUpDown, AtSign, AudioLines, Bell, Book, Bookmark, Box, Brain,
    Bug, Calendar, Camera, ChartColumn, ChartLine, ChevronLeft, ChevronUp, CirclePlay, CircleSlash, Clipboard, Clock,
    Cloud, CloudDownload, Code, Compass, CornerDownLeft, Cpu, CreditCard, Database, Download, Eye, EyeOff, File, Files,
    Film, Flame, FlaskConical, Folder, FolderPlus, GitCompare, GitMerge, GitPullRequest, GripVertical, Hash, Heart,
    House, Inbox, Info, LayoutDashboard, Library, Link, List, ListChecks, ListFilter, Lock, Maximize, Mic,
    Minus, Monitor, Music, Network, Notebook, Package, Palette, PanelBottom, PanelRight, Pause, Play, Plug, Power, Quote,
    Radio, Rocket, RotateCcw, RotateCw, Save, Scissors, ScrollText, Settings, Shield, SlidersHorizontal, Sparkles,
    SquareTerminal, Star, Sun, Moon, Tag, Target, ThumbsUp, Timer, ToggleLeft, TriangleAlert, Type, Upload, User, Users,
    Volume2, VolumeX, Wand, Workflow, ZoomIn, ZoomOut, SkipBack, SkipForward, Shapes, Unlink, Layers, Github
]);

/// `None` for the name of an empty place. A name nobody knows gets a neutral shape, so a button keeps its size.
pub fn glyph(name: &str) -> Option<IconName> {
    use IconName::*;
    let name = name.trim().trim_start_matches("codicon-").trim_start_matches("Icon").split('~').next()?;
    let mut key: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    for end in ["filled", "outline", "icon"] {
        if key.len() > end.len() && key.ends_with(end) {
            key.truncate(key.len() - end.len());
        }
    }
    let short = key.trim_end_matches(|c: char| c.is_ascii_digit());
    Some(match short {
        "" | "blank" => return None,
        "activity" | "pulse" => Activity,
        "add" | "plus" | "new" => Plus,
        "alert" | "warning" | "alerttriangle" | "trianglealert" => TriangleAlert,
        "archive" => Archive,
        "arrowdown" | "down" | "arrowbartodown" => ArrowDown,
        "arrowleft" | "prev" => ArrowLeft,
        "arrowright" | "next" => ArrowRight,
        "arrowup" | "up" => ArrowUp,
        "arrowswap" | "arrowleftright" => ArrowLeftRight,
        "arrowupdown" | "sort" | "chevronsupdown" => ArrowUpDown,
        "at" | "atsign" | "mention" => AtSign,
        "attach" | "paperclip" => Paperclip,
        "audiolines" | "waveform" => AudioLines,
        "beaker" | "flask" | "flaskconical" => FlaskConical,
        "bell" | "bellring" | "notification" => Bell,
        "book" | "bookopen" => Book,
        "bookmark" => Bookmark,
        "bot" | "hubot" | "robot" => Bot,
        "box" | "cube" | "symbolmethod" => Box,
        "brain" => Brain,
        "bug" | "debug" => Bug,
        "calendar" => Calendar,
        "camera" | "devicecamera" => Camera,
        "chat" | "comment" | "message" | "messagesquare" | "messagecircle" => MessageSquare,
        "check" | "tick" => Check,
        "checkcircle" | "circlecheck" | "pass" | "passfilled" | "circlecheckbig" => CircleCheck,
        "checklist" | "listchecks" | "tasklist" => ListChecks,
        "listtodo" => ListTodo,
        "chevrondown" => ChevronDown,
        "chevronleft" => ChevronLeft,
        "chevronright" => ChevronRight,
        "chevronup" => ChevronUp,
        "circle" | "circlelarge" | "record" => Circle,
        "circleslash" | "ban" | "circleoff" => CircleSlash,
        "clippy" | "clipboard" => Clipboard,
        "clock" | "history" => Clock,
        "watch" | "timer" => Timer,
        "close" | "x" => X,
        "xcircle" | "circlex" | "error" => CircleX,
        "cloud" => Cloud,
        "clouddownload" => CloudDownload,
        "code" | "symbolproperty" | "json" => Code,
        "commentdiscussion" | "messagessquare" => MessagesSquare,
        "compass" => Compass,
        "copy" => Copy,
        "cornerdownleft" | "enter" | "reply" => CornerDownLeft,
        "cpu" | "circuitboard" | "chip" => Cpu,
        "creditcard" => CreditCard,
        "dashboard" | "layout" | "layoutdashboard" | "layoutgrid" => LayoutDashboard,
        "database" => Database,
        "debugpause" | "pause" => Pause,
        "debugrestart" | "refresh" | "refreshcw" | "sync" | "reload" => RefreshCw,
        "devicedesktop" | "monitor" | "vm" | "screenfull" => Monitor,
        "discard" | "undo" | "rotateccw" => RotateCcw,
        "redo" | "rotatecw" => RotateCw,
        "download" | "desktopdownload" => Download,
        "edit" | "pencil" | "pencilline" => Pencil,
        "ellipsis" | "kebabvertical" | "more" | "morehorizontal" | "morevertical" => Ellipsis,
        "eye" => Eye,
        "eyeoff" | "eyeclosed" => EyeOff,
        "file" | "gotofile" => File,
        "files" | "references" | "versions" => Files,
        "filetext" | "filecode" => FileText,
        "filemedia" | "image" | "picture" | "photo" => Image,
        "film" | "video" | "devicecameravideo" => Film,
        "filter" | "listfilter" => ListFilter,
        "fit" | "maximize" | "expand" | "fullscreen" => Maximize,
        "flame" | "fire" => Flame,
        "folder" | "folderopened" | "folderopen" | "project" => Folder,
        "newfolder" | "folderplus" => FolderPlus,
        "gauge" => Gauge,
        "gear" | "settings" | "settingsgear" => Settings,
        "gitbranch" | "sourcecontrol" => GitBranch,
        "gitcompare" | "diff" => GitCompare,
        "gitmerge" => GitMerge,
        "gitpullrequest" => GitPullRequest,
        "github" | "markgithub" => Github,
        "globe" | "browser" => Globe,
        "graph" | "barchart" | "chartbar" | "chartcolumn" => ChartColumn,
        "graphline" | "linechart" | "chartline" | "trendingup" => ChartLine,
        "gripper" | "gripvertical" => GripVertical,
        "hash" | "symbolnumeric" => Hash,
        "heart" | "heartpulse" => Heart,
        "help" | "question" | "helpcircle" => MessageCircleQuestionMark,
        "home" | "house" => House,
        "inbox" => Inbox,
        "info" => Info,
        "key" | "keyround" => KeyRound,
        "keyboard" => Keyboard,
        "layers" | "stack" => Layers,
        "layoutsidebarright" | "panelright" => PanelRight,
        "layoutsidebarleft" | "panelleft" => PanelLeft,
        "panel" | "panelbottom" | "layoutpanel" => PanelBottom,
        "library" => Library,
        "lightbulb" => Lightbulb,
        "link" => Link,
        "unlink" => Unlink,
        "linkexternal" | "externallink" => ExternalLink,
        "list" | "listunordered" | "menu" | "threebars" => List,
        "loading" | "loader" | "loadercircle" => LoaderCircle,
        "lock" => Lock,
        "mail" => Mail,
        "mic" => Mic,
        "moon" => Moon,
        "music" => Music,
        "notebook" | "notebooktabs" => Notebook,
        "organization" | "people" | "users" => Users,
        "account" | "person" | "user" => User,
        "package" => Package,
        "paintcan" | "palette" | "symbolcolor" | "colormode" => Palette,
        "pin" => Pin,
        "pinned" | "pinoff" => PinOff,
        "play" | "start" | "run" => Play,
        "playcircle" | "circleplay" => CirclePlay,
        "plug" => Plug,
        "power" => Power,
        "quote" => Quote,
        "radio" | "radiotower" | "broadcast" => Radio,
        "remove" | "minus" | "dash" => Minus,
        "rocket" => Rocket,
        "save" => Save,
        "scissors" => Scissors,
        "search" => Search,
        "send" => Send,
        "server" | "serverprocess" => Server,
        "shield" => Shield,
        "sliders" | "slidershorizontal" => SlidersHorizontal,
        "sparkle" | "sparkles" | "spark" => Sparkles,
        "star" | "starfull" | "starempty" => Star,
        "stop" | "square" | "debugstop" | "stopcircle" => Square,
        "sun" => Sun,
        "tag" => Tag,
        "target" => Target,
        "terminal" => SquareTerminal,
        "thumbsup" => ThumbsUp,
        "tools" | "wrench" => Wrench,
        "trash" => Trash,
        "type" | "symbolstring" | "text" => Type,
        "unmute" | "volume" | "speaker" => Volume2,
        "mute" | "volumex" | "volumeoff" => VolumeX,
        "upload" | "export" | "cloudupload" => Upload,
        "wand" | "magicwand" => Wand,
        "workflow" | "typehierarchy" => Workflow,
        "network" => Network,
        "zap" => Zap,
        "zoomin" => ZoomIn,
        "zoomout" => ZoomOut,
        "end" | "skipforward" => SkipForward,
        "skipback" => SkipBack,
        "puzzle" | "extensions" => Puzzle,
        "scroll" | "scrolltext" | "log" | "output" => ScrollText,
        "alertcircle" | "circlealert" | "issueopened" => CircleAlert,
        _ => Shapes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn both_families_of_names_and_the_unknown_ones_have_a_shape() {
        let path = |name: &str| glyph(name).map(|g| format!("{g:?}"));
        for (codicon, lucide) in [
            ("close", "X"),
            ("debug-restart", "RefreshCw"),
            ("sync~spin", "refresh"),
            ("settings-gear", "Settings"),
            ("trash", "Trash2"),
        ] {
            assert_eq!(path(codicon), path(lucide), "{codicon}");
        }
        assert_eq!(path("ImageIcon"), path("file-media"));
        assert_eq!(path("no-such-icon"), Some("Shapes".into()));
        assert!(glyph("").is_none() && glyph("Blank").is_none());
    }

    #[test]
    fn every_drawing_is_packed() {
        use gpui_kit::AssetSource as _;
        let source = include_str!("icons.rs");
        for line in source.lines().filter(|l| l.contains(" => ") && l.trim_start().starts_with('"')) {
            let name = line.split('"').nth(1).unwrap();
            if let Some(icon) = glyph(name) {
                let path = icon.path();
                assert!(crate::ui::AppAssets.load(&path).unwrap().is_some(), "{name}: {path}");
            }
        }
    }
}
