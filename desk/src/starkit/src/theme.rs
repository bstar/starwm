#[derive(Clone, Copy, Debug)]
pub struct Ink {
    pub fg: u32,
    pub muted: u32,
    pub panel: u32,
    pub body: u32,
    pub rail: u32,
    pub line: u32,
    pub hover: u32,
    pub btn: u32,
    pub accent: u32,
    pub selected: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Astronomy,
    Tahiti,
}
impl Theme {
    pub fn ink(self) -> Ink {
        if self == Theme::Tahiti {
            Ink {
                fg: 0xff20242b,
                muted: 0xff565b63,
                panel: 0xffc6c5bf,
                body: 0xffe9e7e0,
                rail: 0xffdcd9d1,
                line: 0xffbcbab5,
                hover: 0xffdddcd6,
                btn: 0xfff1efe9,
                accent: 0xff94255f,
                selected: 0xfff4dbea,
            }
        } else {
            Ink {
                fg: 0xffedf0f4,
                muted: 0xffa7b3c3,
                panel: 0xff1e2124,
                body: 0xff1a1e24,
                rail: 0xff12151a,
                line: 0xff363e49,
                hover: 0xff2b323c,
                btn: 0xff222832,
                accent: 0xffff92d6,
                selected: 0xff392936,
            }
        }
    }
}
