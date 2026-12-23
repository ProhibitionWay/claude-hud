//! Small terminal chat to try the crate: `cargo run --bin chat -- [folder] [claude options]`.
//! `/stop` interrupts, `/quit` or Ctrl+Z ends. Asks: y, n, or for a question the number of the choice.

use claude_link::{Ask, Block, Event, Options, Session, newest, request};
use std::{
    io::{self, Write},
    path::PathBuf,
    sync::mpsc::channel,
    thread,
    time::Duration,
};

enum Input {
    Claude(Box<Event>),
    Typed(String),
    End,
}

fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1).peekable();
    let cwd = match args.next_if(|a| !a.starts_with('-')) {
        Some(dir) => PathBuf::from(dir),
        None => std::env::current_dir()?,
    };
    let claude = newest().ok_or_else(|| io::Error::other("no Claude found in ~/.local/share/claude/versions"))?;
    println!("Claude {:?} in {}", claude.version, cwd.display());
    let options = Options { exe: claude.exe, cwd, extra_args: args.collect(), ..Options::default() };
    let (session, events) = Session::start(&options)?;

    let (tx, inbox) = channel();
    let typed = tx.clone();
    thread::spawn(move || {
        for e in events {
            let _ = tx.send(Input::Claude(Box::new(e)));
        }
    });
    thread::spawn(move || {
        for line in io::stdin().lines().map_while(Result::ok) {
            let _ = typed.send(Input::Typed(line));
        }
        let _ = typed.send(Input::End);
    });

    let mut waiting: Vec<Ask> = Vec::new();
    let mut busy = false;
    let mut ending = false;
    for input in inbox {
        match input {
            Input::End => ending = true,
            Input::Typed(line) => match line.trim() {
                "" => {}
                "/quit" => break,
                "/stop" => drop(session.interrupt()),
                text if !waiting.is_empty() => {
                    let ask = waiting.remove(0);
                    session.send(reply(&ask, text));
                    waiting.first().map(show);
                }
                text => {
                    busy = true;
                    session.say(text);
                }
            },
            Input::Claude(event) => match *event {
                Event::Text { text, parent: None } => {
                    print!("{text}");
                    io::stdout().flush()?;
                }
                Event::Assistant { blocks, .. } => {
                    for b in blocks {
                        if let Block::ToolUse { name, input, .. } = b {
                            println!("\n[{name}] {}", cut(&input.to_string()));
                        }
                    }
                }
                Event::User { blocks, replay: false, .. } => {
                    for b in blocks {
                        if let Block::ToolResult(r) = b {
                            println!("  {} {}", if r.is_error { "error:" } else { "->" }, cut(&r.text));
                        }
                    }
                }
                Event::Ask(ask) => {
                    if waiting.is_empty() {
                        show(&ask);
                    }
                    waiting.push(ask);
                }
                Event::AskCancelled { request_id } => waiting.retain(|a| a.request_id != request_id),
                Event::Reply { result: Err(e), .. } => println!("[refused] {e}"),
                Event::TurnEnd(t) => {
                    busy = false;
                    println!("\n-- {} (${:.4})", t.reason.unwrap_or_default(), t.cost_usd.unwrap_or_default());
                }
                Event::Unknown(v) => println!("[unknown] {}", cut(&v.to_string())),
                Event::Broken(l) => println!("[not JSON] {}", cut(&l)),
                Event::Exited { stderr } => {
                    println!("Claude ended. {stderr}");
                    break;
                }
                _ => {}
            },
        }
        if ending && !busy {
            break;
        }
    }
    println!("exit code {:?}", session.close(Duration::from_secs(10)));
    Ok(())
}

fn show(ask: &Ask) {
    println!("\n[ALLOW?] {} {}", ask.tool, cut(&ask.input.to_string()));
}

fn reply(ask: &Ask, text: &str) -> serde_json::Value {
    let questions = ask.input["questions"].as_array().filter(|_| ask.tool == "AskUserQuestion");
    if let Some(questions) = questions {
        let picks = text.split_whitespace().map(|n| n.parse::<usize>().ok());
        let answers: Vec<_> = questions
            .iter()
            .zip(picks.chain(std::iter::repeat(None)))
            .map(|(q, pick)| {
                let label = pick.and_then(|n| q["options"][n.wrapping_sub(1)]["label"].as_str()).unwrap_or(text);
                (q["question"].as_str().unwrap_or_default().to_owned(), label.to_owned())
            })
            .collect();
        return request::answer_questions(ask, &answers);
    }
    match text {
        "y" | "yes" => request::allow(ask, &[]),
        "n" | "no" => request::deny(ask, "The user said no."),
        reason => request::deny(ask, reason),
    }
}

fn cut(s: &str) -> String {
    let line: String = s.chars().take(300).collect();
    line.replace('\n', " ")
}
