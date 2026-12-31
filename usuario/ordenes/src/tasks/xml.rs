//! The little XML that the scheduled tasks need: elements, attributes and texts. What it does not
//! understand is an error, and there are no entities other than the usual five and the numbers.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    /// Without its prefix.
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
    /// What it has outside its elements, together.
    pub text: String,
}

/// How deep the elements can go. Those of a task do not go past ten.
const DEEPEST: usize = 64;

impl Node {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn with_text(name: &str, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::new(name)
        }
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == name)
    }

    /// The text of an element inside this one.
    pub fn text_of(&self, name: &str) -> Option<&str> {
        self.child(name).map(|child| child.text.trim())
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(other, _)| other == name);
        found.map(|(_, value)| value.as_str())
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut reader = Reader(text.trim_start_matches('\u{FEFF}'));
        reader.skip()?;
        let node = reader.element(0)?;
        reader.skip()?;
        reader.0.is_empty().then_some(node)
    }

    /// With two spaces for each level, as Windows leaves them.
    pub fn write(&self) -> String {
        let mut text = String::from("<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n");
        self.write_at(0, &mut text);
        text
    }

    /// In one line, as the events are written.
    pub fn write_flat(&self) -> String {
        fn add(node: &Node, target: &mut String) {
            *target += &format!("<{}", node.name);
            for (name, value) in &node.attributes {
                *target += &format!(" {name}='{}'", escape(value).replace('\'', "&apos;"));
            }
            if node.children.is_empty() && node.text.is_empty() {
                *target += "/>";
                return;
            }
            *target += &format!(">{}", escape(&node.text));
            node.children.iter().for_each(|child| add(child, target));
            *target += &format!("</{}>", node.name);
        }
        let mut text = String::new();
        add(self, &mut text);
        text
    }

    fn write_at(&self, level: usize, target: &mut String) {
        let margin = "  ".repeat(level);
        *target += &format!("{margin}<{}", self.name);
        for (name, value) in &self.attributes {
            *target += &format!(" {name}=\"{}\"", escape(value));
        }
        if self.children.is_empty() && self.text.is_empty() {
            *target += " />\r\n";
            return;
        }
        *target += &format!(">{}", escape(&self.text));
        if !self.children.is_empty() {
            *target += "\r\n";
            for child in &self.children {
                child.write_at(level + 1, target);
            }
            *target += &margin;
        }
        *target += &format!("</{}>\r\n", self.name);
    }
}

fn escape(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}

fn unescape(text: &str) -> Option<String> {
    let mut parts = text.split('&');
    let mut result = parts.next()?.to_owned();
    for part in parts {
        let (name, rest) = part.split_once(';')?;
        result.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number = name.strip_prefix('#')?;
                let number = match number.strip_prefix('x') {
                    Some(digits) => u32::from_str_radix(digits, 16),
                    None => number.parse(),
                };
                char::from_u32(number.ok()?)?
            }
        });
        result += rest;
    }
    Some(result)
}

struct Reader<'a>(&'a str);

impl<'a> Reader<'a> {
    fn until(&mut self, end: &str) -> Option<&'a str> {
        let (before, after) = self.0.split_once(end)?;
        self.0 = after;
        Some(before)
    }

    /// Spaces, comments and what is for the programs.
    fn skip(&mut self) -> Option<()> {
        loop {
            self.0 = self.0.trim_start();
            if let Some(rest) = self.0.strip_prefix("<!--") {
                self.0 = rest;
                self.until("-->")?;
            } else if let Some(rest) = self.0.strip_prefix("<?") {
                self.0 = rest;
                self.until("?>")?;
            } else {
                return Some(());
            }
        }
    }

    fn name(&mut self) -> Option<&'a str> {
        let ends = |c: char| c.is_whitespace() || "=/>\"'<".contains(c);
        let (name, rest) = self.0.split_at(self.0.find(ends)?);
        self.0 = rest;
        (!name.is_empty()).then_some(name)
    }

    fn element(&mut self, level: usize) -> Option<Node> {
        if level > DEEPEST {
            return None;
        }
        self.0 = self.0.strip_prefix('<')?;
        let whole = self.name()?;
        let mut node = Node::new(whole.rsplit(':').next()?);
        loop {
            self.0 = self.0.trim_start();
            if let Some(rest) = self.0.strip_prefix("/>") {
                self.0 = rest;
                return Some(node);
            }
            if let Some(rest) = self.0.strip_prefix('>') {
                self.0 = rest;
                break;
            }
            let name = self.name()?;
            self.0 = self.0.trim_start().strip_prefix('=')?.trim_start();
            let quote = self.0.chars().next().filter(|c| "\"'".contains(*c))?;
            self.0 = &self.0[1..];
            let value = self.until(&quote.to_string())?;
            node.attributes.push((name.into(), unescape(value)?));
        }
        loop {
            let at = self.0.find('<')?;
            node.text += &unescape(&self.0[..at])?;
            self.0 = &self.0[at..];
            if let Some(rest) = self.0.strip_prefix("<![CDATA[") {
                self.0 = rest;
                node.text += self.until("]]>")?;
            } else if let Some(rest) = self.0.strip_prefix("</") {
                self.0 = rest;
                let is_same = self.until(">")?.trim_end() == whole;
                if !node.children.is_empty() && node.text.trim().is_empty() {
                    node.text.clear();
                }
                return is_same.then_some(node);
            } else if self.0.starts_with("<!--") || self.0.starts_with("<?") {
                self.skip()?;
            } else {
                node.children.push(self.element(level + 1)?);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_and_comes_back() {
        let text = "\u{FEFF}<?xml version='1.0'?><!-- a --><t:Task a='1 &lt; 2' b=\"x\">\n <A/>\
            <B>one &amp; <![CDATA[<two>]]> &#65;&#x42;</B> </t:Task>\n";
        let node = Node::parse(text).unwrap();
        assert_eq!(node.name, "Task");
        assert_eq!(node.attribute("a"), Some("1 < 2"));
        assert_eq!(node.text_of("B"), Some("one & <two> AB"));
        assert_eq!(node.text_of("A"), Some(""));
        assert_eq!(Node::parse(&node.write()), Some(node));
    }

    #[test]
    fn what_is_wrong_is_nothing() {
        let deep = "<a>".repeat(100_000);
        for text in [
            "",
            "a",
            "<a>",
            "<a></b>",
            "<a b=1/>",
            "<a>&no;</a>",
            "<a/><b/>",
            &deep,
        ] {
            assert_eq!(Node::parse(text), None, "{}", &text[..text.len().min(20)]);
        }
    }
}
