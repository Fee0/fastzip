use iced::Font;
use icedcn::widget::Text;
use icedcn::widget::text::LineHeight;

pub const FONT: &[u8] = include_bytes!("../assets/Lucide.ttf");
const FONT_NAME: &str = "lucide";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Archive,
    ArrowDown,
    ArrowLeft,
    ArrowUp,
    ChevronRight,
    CircleAlert,
    CircleCheck,
    Download,
    File,
    FilePlus,
    Folder,
    FolderOpen,
    Search,
    Settings,
    TriangleAlert,
    X,
}

impl Icon {
    fn codepoint(self) -> &'static str {
        match self {
            Self::Archive => "\u{E041}",
            Self::ArrowDown => "\u{E042}",
            Self::ArrowLeft => "\u{E048}",
            Self::ArrowUp => "\u{E04A}",
            Self::ChevronRight => "\u{E06F}",
            Self::CircleAlert => "\u{E077}",
            Self::CircleCheck => "\u{E226}",
            Self::Download => "\u{E0B2}",
            Self::File => "\u{E0C0}",
            Self::FilePlus => "\u{E0C9}",
            Self::Folder => "\u{E0D7}",
            Self::FolderOpen => "\u{E247}",
            Self::Search => "\u{E151}",
            Self::Settings => "\u{E154}",
            Self::TriangleAlert => "\u{E193}",
            Self::X => "\u{E1B2}",
        }
    }

    pub fn view<'a>(self, size: f32) -> Text<'a> {
        Text::new(self.codepoint())
            .size(size)
            .line_height(LineHeight::Relative(1.0))
            .font(Font::new(FONT_NAME))
            .selectable(false)
    }
}
