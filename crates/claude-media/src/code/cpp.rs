//! Finds what a C++ file defines and declares, Unreal's macros included. No compiler: it follows brackets, not meaning, and
//! passes over what it can't follow.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Type,
    Function,
    Variable,
    Macro,
}

#[derive(Debug)]
pub struct Item {
    pub name: String,
    /// The classes and namespaces around it, also those written before the name.
    pub scope: Vec<String>,
    pub kind: Kind,
    /// With the macros that belong to it, like UFUNCTION.
    pub start: usize,
    pub end: usize,
    /// From `{` to after `}`.
    pub body: Option<(usize, usize)>,
    pub parents: Vec<String>,
}

pub struct Parsed {
    /// The text without comments, strings and `#` lines: spaces in their place, so positions stay the same.
    pub mask: Vec<u8>,
    pub items: Vec<Item>,
}

pub fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

pub fn parse(src: &str) -> Parsed {
    let (mask, defines) = mask(src.as_bytes());
    let mut p = Parser { m: &mask, items: defines };
    p.block(0, &mut Vec::new(), false);
    let items = p.items;
    Parsed { mask, items }
}

fn blank(m: &mut [u8]) {
    m.iter_mut().filter(|b| **b != b'\n').for_each(|b| *b = b' ');
}

fn mask(s: &[u8]) -> (Vec<u8>, Vec<Item>) {
    let mut m = s.to_vec();
    let mut defines = Vec::new();
    // Each `#if`, `#else`, `#endif`: its place and its first letters.
    let mut turns: Vec<(usize, &[u8])> = Vec::new();
    let (mut i, mut fresh) = (0, true);
    let find = |from: usize, what: &[u8]| {
        s[from.min(s.len())..].windows(what.len()).position(|w| w == what).map_or(s.len(), |p| from + p + what.len())
    };
    while i < s.len() {
        let start = i;
        match s[i] {
            b'\n' => {
                fresh = true;
                i += 1;
                continue;
            }
            b' ' | b'\t' | b'\r' => {
                i += 1;
                continue;
            }
            b'/' if s.get(i + 1) == Some(&b'/') => {
                while i < s.len() && s[i] != b'\n' {
                    i += 1;
                }
                blank(&mut m[start..i]);
                continue;
            }
            b'/' if s.get(i + 1) == Some(&b'*') => {
                i = find(i + 2, b"*/");
                blank(&mut m[start..i]);
                continue;
            }
            b'#' if fresh => {
                while i < s.len() && s[i] != b'\n' {
                    let goes_on = s[i] == b'\\' && matches!(s.get(i + 1), Some(b'\n' | b'\r'));
                    i += if goes_on { if s[i + 1] == b'\r' { 3 } else { 2 } } else { 1 };
                }
                i = i.min(s.len());
                let line = s[start + 1..i].trim_ascii();
                let word = &line[..line.iter().position(|b| !is_word(*b)).unwrap_or(line.len())];
                if word == b"define" {
                    let rest = line[6..].trim_ascii_start();
                    let name = &rest[..rest.iter().position(|b| !is_word(*b)).unwrap_or(rest.len())];
                    // Nothing behind the name: mostly the guard of a header.
                    if !name.is_empty() && name.len() < rest.len() {
                        defines.push(Item {
                            name: String::from_utf8_lossy(name).into_owned(),
                            scope: Vec::new(),
                            kind: Kind::Macro,
                            start,
                            end: i,
                            body: None,
                            parents: Vec::new(),
                        });
                    }
                } else if word.starts_with(b"if") || word.starts_with(b"el") || word == b"endif" {
                    turns.push((start, line));
                }
                blank(&mut m[start..i]);
                continue;
            }
            b'"' => {
                let raw = i > 0 && s[i - 1] == b'R';
                if raw {
                    let open = s[i..].iter().position(|b| *b == b'(').map_or(s.len(), |p| i + p);
                    let mut close = vec![b')'];
                    close.extend(&s[(i + 1).min(open)..open]);
                    close.push(b'"');
                    i = find(open, &close);
                } else {
                    i = quoted(s, i, b'"');
                }
                blank(&mut m[start + 1..i.max(start + 1)]);
            }
            b'\'' => {
                let word = m[..i].iter().rev().take_while(|b| is_word(**b) || **b == b'\'').count();
                if word > 0 && m[i - word].is_ascii_digit() {
                    i += 1;
                } else {
                    i = quoted(s, i, b'\'');
                    blank(&mut m[start + 1..i.max(start + 1)]);
                }
            }
            _ => i += 1,
        }
        fresh = false;
    }
    one_branch(&mut m, &turns);
    (m, defines)
}

fn quoted(s: &[u8], mut i: usize, end: u8) -> usize {
    i += 1;
    while i < s.len() && s[i] != b'\n' {
        match s[i] {
            b'\\' => i += 1,
            b if b == end => return i + 1,
            _ => {}
        }
        i += 1;
    }
    i.min(s.len())
}

/// Where the branches of an `#if` open brackets that only the lines after `#endif` close, one branch has to do.
fn one_branch(m: &mut [u8], turns: &[(usize, &[u8])]) {
    let mut open: Vec<Vec<usize>> = Vec::new();
    for (n, (_, line)) in turns.iter().enumerate() {
        if line.starts_with(b"if") {
            open.push(vec![n]);
        } else if let Some(o) = open.last_mut() {
            o.push(n);
            if !line.starts_with(b"endif") {
                continue;
            }
            let parts = open.pop().expect("just seen");
            let span = |k: usize| turns[parts[k]].0..turns[parts[k + 1]].0;
            let off = turns[parts[0]].1 == b"if 0";
            let net = |r: std::ops::Range<usize>| {
                m[r].iter().fold((0, 0), |(a, b), c| match c {
                    b'{' => (a + 1, b),
                    b'}' => (a - 1, b),
                    b'(' => (a, b + 1),
                    b')' => (a, b - 1),
                    _ => (a, b),
                })
            };
            let uneven = net(span(0)) != (0, 0);
            if off {
                blank(&mut m[span(0)]);
            } else if uneven {
                (1..parts.len() - 1).for_each(|k| blank(&mut m[span(k)]));
            }
        }
    }
}

struct Parser<'a> {
    m: &'a [u8],
    items: Vec<Item>,
}

/// They belong to what follows. Other macros stand for themselves.
fn belongs(word: &str) -> bool {
    matches!(word, "UCLASS" | "USTRUCT" | "UENUM" | "UINTERFACE" | "UFUNCTION" | "UPROPERTY" | "UDELEGATE" | "MS_ALIGN")
        || word.starts_with("UE_DEPRECATED")
}

fn is_macro(word: &str) -> bool {
    word.len() > 2 && word.bytes().any(|b| b.is_ascii_uppercase()) && {
        word.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            || ["DECLARE_", "DEFINE_", "IMPLEMENT_"].iter().any(|p| word.starts_with(p))
    }
}

impl Parser<'_> {
    fn at(&self, i: usize) -> u8 {
        self.m.get(i).copied().unwrap_or(0)
    }

    fn skip(&self, mut i: usize) -> usize {
        while i < self.m.len() && self.m[i].is_ascii_whitespace() {
            i += 1;
        }
        i
    }

    fn word(&self, i: usize) -> &str {
        let rest = &self.m[i.min(self.m.len())..];
        std::str::from_utf8(&rest[..rest.iter().position(|b| !is_word(*b)).unwrap_or(rest.len())]).unwrap_or("")
    }

    /// After the bracket that closes the one at `i`.
    fn close(&self, i: usize) -> usize {
        let mut depth = 0usize;
        for (n, b) in self.m[i..].iter().enumerate() {
            match b {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return i + n + 1;
                    }
                }
                _ => {}
            }
        }
        self.m.len()
    }

    /// After the `>` for the `<` at `i`, if it is one of a template.
    fn angle(&self, i: usize) -> Option<usize> {
        let (mut j, mut depth) = (i, 0);
        while j < self.m.len() {
            match self.m[j] {
                b'<' => depth += 1,
                b'>' if self.m[j - 1] != b'-' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j + 1);
                    }
                }
                b'(' | b'[' => {
                    j = self.close(j);
                    continue;
                }
                b';' | b'{' | b'}' | b')' => return None,
                _ => {}
            }
            j += 1;
        }
        None
    }

    /// The name that ends before `end`, with the names before its `::`.
    fn name_before(&self, end: usize) -> Option<(Vec<String>, String)> {
        let back = |mut e: usize| {
            while e > 0 && self.m[e - 1].is_ascii_whitespace() {
                e -= 1;
            }
            e
        };
        let mut parts: Vec<String> = Vec::new();
        let mut e = back(end);
        loop {
            if !parts.is_empty() && e > 0 && self.m[e - 1] == b'>' {
                let mut depth = 0;
                while e > 0 {
                    e -= 1;
                    match self.m[e] {
                        b'>' => depth += 1,
                        b'<' => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                }
                e = back(e);
            }
            let mut s = e;
            while s > 0 && is_word(self.m[s - 1]) {
                s -= 1;
            }
            if s == e || self.m[s].is_ascii_digit() {
                break;
            }
            if parts.is_empty() && s > 0 && self.m[s - 1] == b'~' {
                s -= 1;
            }
            parts.push(String::from_utf8_lossy(&self.m[s..e]).into_owned());
            let b = back(s);
            if b < 2 || &self.m[b - 2..b] != b"::" {
                break;
            }
            e = back(b - 2);
        }
        let name = parts.first()?.clone();
        Some((parts[1..].iter().rev().cloned().collect(), name))
    }

    fn push(&mut self, scope: &[String], (more, name): (Vec<String>, String), item: Item) {
        let scope = scope.iter().cloned().chain(more).collect();
        self.items.push(Item { name, scope, ..item });
    }

    /// Reads up to the `}` of a class or namespace. Returns the place after it.
    fn block(&mut self, mut i: usize, scope: &mut Vec<String>, inner: bool) -> usize {
        loop {
            i = self.skip(i);
            match self.at(i) {
                0 if i >= self.m.len() => return i,
                b';' => i += 1,
                b'}' => {
                    i += 1;
                    if inner {
                        return i;
                    }
                }
                _ => {
                    let after = self.word(i).len();
                    let next = self.skip(i + after);
                    let label = matches!(self.word(i), "public" | "protected" | "private");
                    if label && self.at(next) == b':' && self.at(next + 1) != b':' {
                        i = next + 1;
                    } else {
                        let end = self.statement(i, scope);
                        // Whatever happens, it goes on.
                        i = end.max(i + 1);
                    }
                }
            }
        }
    }

    fn statement(&mut self, start: usize, scope: &mut Vec<String>) -> usize {
        let blank = |kind, end, body| Item {
            name: String::new(),
            scope: Vec::new(),
            kind,
            start,
            end,
            body,
            parents: Vec::new(),
        };
        let mut head = start;
        loop {
            let word = self.word(head).to_owned();
            let open = self.skip(head + word.len());
            // Alone on its line, like THIRD_PARTY_INCLUDES_END.
            let alone = self.m[head + word.len()..open].contains(&b'\n') && !word.ends_with("_API");
            if is_macro(&word) && alone && !matches!(self.at(open), b'(' | b';' | b'{') {
                return head + word.len();
            }
            if !is_macro(&word) || self.at(open) != b'(' {
                break;
            }
            let close = self.close(open);
            let next = self.skip(close);
            if belongs(&word) {
                head = next;
                continue;
            }
            if self.at(next) == b'{' {
                break;
            }
            // `DECLARE_DELEGATE_OneParam(FName, ...)`, `DECLARE_DELEGATE_RetVal(bool, FName)`.
            if ["DECLARE_", "DEFINE_", "IMPLEMENT_"].iter().any(|p| word.starts_with(p)) {
                let args = &self.m[open + 1..close.saturating_sub(1).max(open + 1)];
                let nth = usize::from(word.contains("_RetVal"));
                let name = args.split(|b| *b == b',').nth(nth).map(|a| String::from_utf8_lossy(a).trim().to_owned());
                if let Some(name) = name.filter(|n| !n.is_empty() && n.bytes().all(is_word)) {
                    let end = if self.at(next) == b';' { next + 1 } else { close };
                    self.push(scope, (Vec::new(), name), blank(Kind::Macro, end, None));
                }
            }
            return close;
        }
        let first = self.word(head).to_owned();
        if first == "template" {
            let open = self.skip(head + 8);
            if let Some(end) = (self.at(open) == b'<').then(|| self.angle(open)).flatten() {
                head = self.skip(end);
            }
        }
        // The `(` of the parameters, of a macro in between, where the name of a variable ends, and commas between names.
        let (mut paren, mut odd, mut stop) = (None, None, None);
        let mut commas = Vec::new();
        let (mut eq, mut init, mut operator) = (false, false, None);
        let mut j = head;
        while j < self.m.len() {
            let b = self.m[j];
            if is_word(b) {
                let word = self.word(j);
                let len = word.len().max(1);
                if word == "operator" && !eq && paren.is_none() {
                    let from = j;
                    j = self.skip(j + len);
                    if self.at(j) == b'(' {
                        j = self.close(j);
                    }
                    while j < self.m.len() && !matches!(self.m[j], b'(' | b';' | b'{') {
                        j += 1;
                    }
                    let name: String = String::from_utf8_lossy(&self.m[from..j]).split_whitespace().collect();
                    let quals = (from >= 2 && &self.m[from - 2..from] == b"::").then(|| self.name_before(from - 2));
                    let more = quals.flatten().map(|(mut q, n)| {
                        q.push(n);
                        q
                    });
                    operator = Some((more.unwrap_or_default(), name));
                    paren = Some(j);
                    if self.at(j) == b'(' {
                        j = self.close(j);
                    }
                    continue;
                }
                j += len;
                continue;
            }
            match b {
                b'(' => {
                    if paren.is_none() && !eq {
                        let name = self.name_before(j).map(|(_, n)| n).unwrap_or_default();
                        let word = matches!(
                            name.as_str(),
                            "alignas" | "decltype" | "__declspec" | "explicit" | "noexcept" | "requires" | "__pragma"
                        );
                        if word || is_macro(&name) {
                            odd = odd.or((!word).then_some(j));
                        } else {
                            paren = Some(j);
                        }
                    }
                    j = self.close(j);
                    continue;
                }
                b'[' => {
                    stop = stop.or(Some(j));
                    j = self.close(j);
                    continue;
                }
                b'<' if !eq => {
                    if let Some(end) = self.angle(j) {
                        j = end;
                        continue;
                    }
                }
                b'=' => {
                    stop = stop.or(Some(j));
                    eq = true;
                }
                b',' if paren.is_none() => {
                    commas.push(stop.take().unwrap_or(j));
                    eq = false;
                }
                b':' if self.at(j + 1) == b':' => j += 1,
                b':' if paren.is_some() => init = true,
                b':' => stop = stop.or(Some(j)),
                b';' => {
                    let item = blank(if paren.is_some() { Kind::Function } else { Kind::Variable }, j + 1, None);
                    self.declared(scope, head, paren, operator, commas, stop.unwrap_or(j), item);
                    return j + 1;
                }
                b'}' => return j,
                b'{' => {
                    let ty = if paren.is_none() && !eq { self.type_head(head, j) } else { None };
                    if let Some((word, name, parents)) = ty {
                        if word == "namespace" || word == "extern" {
                            let names: Vec<_> = name.split("::").filter(|n| !n.is_empty()).map(String::from).collect();
                            scope.extend(names.iter().cloned());
                            let end = self.block(j + 1, scope, true);
                            scope.truncate(scope.len() - names.len());
                            return end;
                        }
                        let place = self.items.len();
                        let end = if word == "enum" || name.is_empty() {
                            self.close(j)
                        } else {
                            scope.push(name.clone());
                            let end = self.block(j + 1, scope, true);
                            scope.pop();
                            end
                        };
                        let semi = self.m[end..].iter().position(|b| matches!(b, b';' | b'{' | b'}'));
                        let whole = semi.filter(|p| self.at(end + p) == b';').map_or(end, |p| end + p + 1);
                        if !name.is_empty() {
                            let item = Item { parents, ..blank(Kind::Type, whole, Some((j, end))) };
                            let scope = scope.clone();
                            self.items.insert(place, Item { name, scope, ..item });
                        }
                        return whole;
                    }
                    let before = self.m[..j].iter().rev().find(|b| !b.is_ascii_whitespace()).copied().unwrap_or(0);
                    let part = init && (is_word(before) || before == b'>');
                    let end = self.close(j);
                    if eq || part || (paren.is_none() && odd.is_none()) {
                        stop = stop.or(Some(j));
                        j = end;
                        continue;
                    }
                    let at = paren.or(odd).expect("one of them");
                    if let Some(name) = operator.or_else(|| self.name_before(at)) {
                        self.push(scope, name, blank(Kind::Function, end, Some((j, end))));
                    }
                    return end;
                }
                _ => {}
            }
            j += 1;
        }
        j
    }

    #[expect(clippy::too_many_arguments, reason = "all that a statement found out")]
    fn declared(
        &mut self,
        scope: &[String],
        head: usize,
        paren: Option<usize>,
        operator: Option<(Vec<String>, String)>,
        commas: Vec<usize>,
        stop: usize,
        item: Item,
    ) {
        let first = self.word(head).to_owned();
        if matches!(first.as_str(), "friend" | "return" | "goto" | "static_assert") {
            return;
        }
        if first == "using" && !self.m[head..item.end].contains(&b'=') {
            return;
        }
        // `class AActor;` only says that there is one.
        if paren.is_none()
            && self.type_head(head, stop).is_some_and(|(word, name, _)| {
                let rest = String::from_utf8_lossy(&self.m[head..stop]).trim_end().ends_with(&name);
                word != "extern" && rest && self.type_words(head, stop) == 1
            })
        {
            return;
        }
        if let Some(at) = paren {
            if let Some(name) = operator.or_else(|| self.name_before(at)) {
                self.push(scope, name, item);
            }
            return;
        }
        for end in commas.into_iter().chain([stop]) {
            if let Some(name) = self.name_before(end) {
                let same = Item { name: String::new(), scope: Vec::new(), parents: Vec::new(), ..item };
                self.push(scope, name, same);
            }
        }
    }

    /// How many names follow `class` or `struct`, without the `X_API` one.
    fn type_words(&self, head: usize, end: usize) -> usize {
        let text = String::from_utf8_lossy(&self.m[head..end]).into_owned();
        let words = text.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty());
        words
            .filter(|w| !matches!(*w, "class" | "struct" | "enum" | "union" | "typedef") && !w.ends_with("_API"))
            .count()
    }

    /// For the start of a class, struct, enum, union, namespace or `extern "C"`: its word, name and parents.
    fn type_head(&self, head: usize, end: usize) -> Option<(String, String, Vec<String>)> {
        let mut i = head;
        while matches!(self.word(i), "typedef" | "static" | "inline" | "const" | "constexpr") {
            i = self.skip(i + self.word(i).len());
        }
        let word = self.word(i).to_owned();
        if !matches!(word.as_str(), "class" | "struct" | "enum" | "union" | "namespace" | "extern") {
            return None;
        }
        i = self.skip(i + word.len());
        if word == "extern" {
            return (self.at(i) == b'"').then(|| (word, String::new(), Vec::new()));
        }
        let mut name = String::new();
        while i < end {
            let w = self.word(i).to_owned();
            if w.is_empty() {
                match self.at(i) {
                    b':' if self.at(i + 1) == b':' => {
                        name.push_str("::");
                        i = self.skip(i + 2);
                        continue;
                    }
                    b'<' => {
                        i = self.skip(self.angle(i)?);
                        continue;
                    }
                    b'[' => {
                        i = self.skip(self.close(i));
                        continue;
                    }
                    _ => break,
                }
            }
            let next = self.skip(i + w.len());
            if self.at(next) == b'(' {
                i = self.skip(self.close(next));
                continue;
            }
            let noise = matches!(w.as_str(), "final" | "class" | "struct") || w.ends_with("_API");
            if !noise {
                if name.is_empty() || name.ends_with("::") { name.push_str(&w) } else { name = w }
            }
            i = next;
        }
        let mut parents = Vec::new();
        if self.at(i) == b':' && i < end && word != "enum" {
            let mut depth = 0;
            let list: String = String::from_utf8_lossy(&self.m[i + 1..end])
                .chars()
                .filter(|c| {
                    depth += i32::from(*c == '<');
                    let out = depth == 0;
                    depth -= i32::from(*c == '>');
                    out
                })
                .collect();
            for p in list.split(',') {
                let last =
                    p.split_whitespace().rfind(|w| !matches!(*w, "public" | "private" | "protected" | "virtual"));
                parents.extend(last.map(String::from));
            }
        }
        Some((word, name, parents))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(src: &str) -> Vec<String> {
        parse(src)
            .items
            .iter()
            .map(|i| {
                let full: Vec<_> = i.scope.iter().chain([&i.name]).cloned().collect();
                let mark = match (i.kind, i.body) {
                    (Kind::Type, _) => "type ",
                    (Kind::Macro, _) => "macro ",
                    (Kind::Variable, _) => "var ",
                    (Kind::Function, Some(_)) => "def ",
                    (Kind::Function, None) => "decl ",
                };
                format!("{mark}{}", full.join("::"))
            })
            .collect()
    }

    #[test]
    fn an_unreal_header() {
        let src = r#"
#pragma once
#define LT_MAX(a, b) \
    ((a) > (b) ? (a) : (b))
class UTexture; struct FHit;
DECLARE_DYNAMIC_MULTICAST_DELEGATE_OneParam(FOnBook, int32, Id);
DECLARE_DELEGATE_RetVal_OneParam(bool, FAsk, int32);
UENUM(BlueprintType)
enum class EShelf : uint8 { Oak UMETA(DisplayName = "Oak; {"), Pine };
/** A library. */
UCLASS(Blueprintable, meta = (A = "}"))
class LIB_API ULibrary : public UObject, public TShared<ULibrary, int>
{
    GENERATED_BODY()
public:
    ULibrary();
    ~ULibrary() override;
    // Adds one.
    UFUNCTION(BlueprintCallable, Category = "Books")
    bool AddBook(const FName& Name, TArray<int> Shelf = {1, 2}) const;
    virtual int Count() const { return Books.Num(); }
    bool operator==(const ULibrary& O) const;
    TFunction<void(int32)> Done;
    virtual void Pure() PURE_VIRTUAL(ULibrary::Pure, return;);
protected:
    UPROPERTY(EditAnywhere)
    TMap<FName, TArray<int32>> Books;
    float X = 1'000.f, Y{2};
    uint8 bOpen : 1;
    struct FInner { int A; };
    UPROPERTY() TObjectPtr<class UTexture> Picture;
};
"#;
        assert_eq!(
            names(src),
            [
                "macro LT_MAX",
                "macro FOnBook",
                "macro FAsk",
                "type EShelf",
                "type ULibrary",
                "decl ULibrary::ULibrary",
                "decl ULibrary::~ULibrary",
                "decl ULibrary::AddBook",
                "def ULibrary::Count",
                "decl ULibrary::operator==",
                "var ULibrary::Done",
                "decl ULibrary::Pure",
                "var ULibrary::Books",
                "var ULibrary::X",
                "var ULibrary::Y",
                "var ULibrary::bOpen",
                "type ULibrary::FInner",
                "var ULibrary::FInner::A",
                "var ULibrary::Picture",
            ]
        );
        let p = parse(src);
        let class = p.items.iter().find(|i| i.name == "ULibrary").unwrap();
        assert_eq!(class.parents, ["UObject", "TShared"]);
        assert!(src[class.start..].starts_with("UCLASS") && src[..class.end].ends_with("};"));
        let add = p.items.iter().find(|i| i.name == "AddBook").unwrap();
        assert!(src[add.start..add.end].starts_with("UFUNCTION") && src[add.start..add.end].ends_with("const;"));
    }

    #[test]
    fn a_source_file() {
        let src = r##"
THIRD_PARTY_INCLUDES_START
#include <x.h>
THIRD_PARTY_INCLUDES_END
namespace A::B { static int Helper(int X) { return X; } }
namespace { constexpr float Big = 2.f; const FColor Colours[] = { {1, 2}, {3, 4} }; }
static TAutoConsoleVariable<int32> CVarX(TEXT("lt.X"), 1, TEXT("x } y"));
ULibrary::ULibrary() : Super(1), Books{ 3 }, Other(2)
{
    auto F = [this]() { return TEXT("}"); };
}
#if WITH_EDITOR
void ULibrary::Tick(float D) {
#else
void ULibrary::Tick(double D) {
#endif
    if (D > 0) { /* } */ char C = '}'; }
}
#if 0
void Gone() {
#endif
template <typename T> T* TBox<T>::Get() const { return R"x(})")x"; }
TArray<int> ULibrary::Make() { return {}; }
IMPLEMENT_SIMPLE_AUTOMATION_TEST(FBookTest, "LT.Book", 1)
bool FBookTest::RunTest(const FString& P) { return true; }
struct FHit* Find(int A) { return nullptr; }
"##;
        assert_eq!(
            names(src),
            [
                "def A::B::Helper",
                "var Big",
                "var Colours",
                "decl CVarX",
                "def ULibrary::ULibrary",
                "def ULibrary::Tick",
                "def TBox::Get",
                "def ULibrary::Make",
                "macro FBookTest",
                "def FBookTest::RunTest",
                "def Find",
            ]
        );
    }

    #[test]
    fn cut_off_text_ends() {
        let src = "UCLASS() class A : public B { void F(int { \" '\n /* # ( < R\"x( operator template <class T";
        for n in 0..=src.len() {
            parse(&src[..n]);
            parse(&src[n..]);
        }
    }
}
