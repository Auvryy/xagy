//! Lightweight Unicode/ASCII renderer for Mermaid diagrams inside `/artifact`.
//!
//! Supports flowcharts (`flowchart` / `graph`) and sequence diagrams (`sequenceDiagram`),
//! with bounded node/edge caps and a framed fallback for other Mermaid diagram types.

use std::collections::HashMap;

const MAX_NODES: usize = 40;
const MAX_EDGES: usize = 60;
const MAX_SEQ_PARTICIPANTS: usize = 10;
const MAX_SEQ_MESSAGES: usize = 50;

/// Render a Mermaid code block into plain terminal lines using Unicode box drawing.
pub fn render_mermaid_ascii(source: &str) -> Vec<String> {
    let lines: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .collect();
    let Some(&first) = lines.first() else {
        return vec!["(empty mermaid diagram)".to_string()];
    };
    let lower = first.to_ascii_lowercase();
    if lower.starts_with("flowchart") || lower.starts_with("graph") {
        let dir = first
            .split_whitespace()
            .nth(1)
            .unwrap_or("TD")
            .to_ascii_uppercase();
        let horizontal = matches!(dir.as_str(), "LR" | "RL");
        return render_flowchart(&lines[1..], horizontal);
    }
    if lower.starts_with("sequencediagram") {
        return render_sequence(&lines[1..]);
    }
    render_fallback(first, &lines[1..])
}

#[derive(Debug, Clone)]
struct FlowEdge {
    from: String,
    to: String,
    label: Option<String>,
    dashed: bool,
}

fn parse_node_token(raw: &str) -> (String, Option<String>) {
    let s = raw.trim().trim_end_matches(';').trim();
    for (open, close) in [
        ("([", "])"),
        ("((", "))"),
        ("[[", "]]"),
        ("[", "]"),
        ("(", ")"),
        ("{", "}"),
    ] {
        if let Some(idx) = s.find(open)
            && s.ends_with(close)
            && idx > 0
        {
            let id = s[..idx].trim().to_string();
            let inner = s[idx + open.len()..s.len() - close.len()]
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
            if !id.is_empty() {
                return (id, (!inner.is_empty()).then_some(inner));
            }
        }
    }
    let id: String = s
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .collect();
    (if id.is_empty() { s.to_string() } else { id }, None)
}

fn split_flow_edge(line: &str) -> Option<(&str, &str, Option<String>, bool)> {
    // Support: A -->|lbl| B, A -- lbl --> B, A -.->|lbl| B, A -. lbl .-> B, A --> B, A ==> B
    if let Some((left, rest)) = line.split_once("-->") {
        let (lbl, right) = extract_pipe_label(rest);
        return Some((left.trim(), right.trim(), lbl, false));
    }
    if let Some((left, rest)) = line.split_once("-.->") {
        let (lbl, right) = extract_pipe_label(rest);
        return Some((left.trim(), right.trim(), lbl, true));
    }
    if let Some((left, rest)) = line.split_once("==>") {
        let (lbl, right) = extract_pipe_label(rest);
        return Some((left.trim(), right.trim(), lbl, false));
    }
    if let Some((left, rest)) = line.split_once(" -- ")
        && let Some((lbl, right)) = rest.split_once(" --> ")
    {
        return Some((
            left.trim(),
            right.trim(),
            Some(lbl.trim().trim_matches('"').to_string()),
            false,
        ));
    }
    if let Some((left, rest)) = line.split_once(" -. ")
        && let Some((lbl, right)) = rest.split_once(" .-> ")
    {
        return Some((
            left.trim(),
            right.trim(),
            Some(lbl.trim().trim_matches('"').to_string()),
            true,
        ));
    }
    None
}

fn extract_pipe_label(rest: &str) -> (Option<String>, &str) {
    let trimmed = rest.trim_start();
    if let Some(after_open) = trimmed.strip_prefix('|')
        && let Some((lbl, after_close)) = after_open.split_once('|')
    {
        let clean = lbl.trim().trim_matches('"').to_string();
        return ((!clean.is_empty()).then_some(clean), after_close.trim());
    }
    (None, trimmed)
}

fn render_flowchart(lines: &[&str], horizontal: bool) -> Vec<String> {
    let mut labels: HashMap<String, String> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut edges: Vec<FlowEdge> = Vec::new();
    let mut truncated = false;

    let mut register = |id: String, lbl: Option<String>| {
        if !labels.contains_key(&id) {
            if order.len() >= MAX_NODES {
                return;
            }
            order.push(id.clone());
            labels.insert(id.clone(), lbl.unwrap_or_else(|| id.clone()));
        } else if let Some(l) = lbl {
            labels.insert(id, l);
        }
    };

    for &raw in lines {
        let line = raw.trim().trim_end_matches(';');
        if line.is_empty()
            || line.starts_with("subgraph ")
            || line == "end"
            || line.starts_with("classDef ")
            || line.starts_with("class ")
            || line.starts_with("style ")
            || line.starts_with("linkStyle ")
        {
            continue;
        }
        if let Some((lraw, rraw, elbl, dashed)) = split_flow_edge(line) {
            if edges.len() >= MAX_EDGES {
                truncated = true;
                continue;
            }
            let (lid, llbl) = parse_node_token(lraw);
            let (rid, rlbl) = parse_node_token(rraw);
            if lid.is_empty() || rid.is_empty() {
                continue;
            }
            register(lid.clone(), llbl);
            register(rid.clone(), rlbl);
            edges.push(FlowEdge {
                from: lid,
                to: rid,
                label: elbl,
                dashed,
            });
        } else {
            let (id, lbl) = parse_node_token(line);
            if !id.is_empty() {
                register(id, lbl);
            }
        }
    }

    if edges.is_empty() && order.is_empty() {
        return render_fallback("flowchart", lines);
    }

    let mut out = vec![format!(
        "┌─ mermaid flowchart ({}) ─",
        if horizontal { "LR" } else { "TD" }
    )];

    if edges.is_empty() {
        for id in &order {
            let lbl = labels.get(id).map_or(id.as_str(), String::as_str);
            out.push(format!("│  [ {lbl} ]"));
        }
    } else if horizontal {
        for e in &edges {
            let from = labels.get(&e.from).map_or(e.from.as_str(), String::as_str);
            let to = labels.get(&e.to).map_or(e.to.as_str(), String::as_str);
            let arrow = match (&e.label, e.dashed) {
                (Some(l), true) => format!(" ┄┄({l})┄▶ "),
                (Some(l), false) => format!(" ──({l})──▶ "),
                (None, true) => " ┄┄┄▶ ".to_string(),
                (None, false) => " ───▶ ".to_string(),
            };
            out.push(format!("│  [ {from} ]{arrow}[ {to} ]"));
        }
    } else {
        for (i, e) in edges.iter().enumerate() {
            let from = labels.get(&e.from).map_or(e.from.as_str(), String::as_str);
            let to = labels.get(&e.to).map_or(e.to.as_str(), String::as_str);
            let same_chain = i > 0 && edges[i - 1].to == e.from;
            if !same_chain {
                if i > 0 {
                    out.push("│".to_string());
                }
                out.push(format!("│  ┌─{}─┐", "─".repeat(from.chars().count())));
                out.push(format!("│  │ {from} │"));
                out.push(format!("│  └─{}─┘", "─".repeat(from.chars().count())));
            }
            let stem = if e.dashed { "┆" } else { "│" };
            match &e.label {
                Some(l) => out.push(format!("│    {stem} ({l})")),
                None => out.push(format!("│    {stem}")),
            }
            out.push("│    ▼".to_string());
            out.push(format!("│  ┌─{}─┐", "─".repeat(to.chars().count())));
            out.push(format!("│  │ {to} │"));
            out.push(format!("│  └─{}─┘", "─".repeat(to.chars().count())));
        }
    }

    if truncated {
        out.push(format!("│  … capped at {MAX_EDGES} edges"));
    }
    out.push("└────────────────────────".to_string());
    out
}

#[derive(Debug, Clone)]
struct SeqMsg {
    from: usize,
    to: usize,
    text: String,
    dashed: bool,
}

fn render_sequence(lines: &[&str]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let mut names: HashMap<String, String> = HashMap::new();
    let mut msgs: Vec<SeqMsg> = Vec::new();

    let mut ensure_actor = |id: &str, alias: Option<&str>| -> Option<usize> {
        if let Some(pos) = ids.iter().position(|x| x == id) {
            if let Some(a) = alias {
                names.insert(id.to_string(), a.to_string());
            }
            return Some(pos);
        }
        if ids.len() >= MAX_SEQ_PARTICIPANTS {
            return None;
        }
        let idx = ids.len();
        ids.push(id.to_string());
        names.insert(id.to_string(), alias.unwrap_or(id).to_string());
        Some(idx)
    };

    for &raw in lines {
        let line = raw.trim();
        if let Some(rest) = line
            .strip_prefix("participant ")
            .or_else(|| line.strip_prefix("actor "))
        {
            if let Some((id, alias)) = rest.split_once(" as ") {
                ensure_actor(id.trim(), Some(alias.trim()));
            } else {
                ensure_actor(rest.trim(), None);
            }
            continue;
        }
        if msgs.len() >= MAX_SEQ_MESSAGES {
            continue;
        }
        let parsed = [("-->>", true), ("->>", false), ("-->", true), ("->", false)]
            .into_iter()
            .find_map(|(op, dashed)| {
                let (left, right) = line.split_once(op)?;
                let (to_raw, text) = right.split_once(':').unwrap_or((right, ""));
                let from = left.trim();
                let to = to_raw.trim().trim_start_matches(['+', '-']);
                if from.is_empty() || to.is_empty() {
                    return None;
                }
                Some((from, to, text.trim().to_string(), dashed))
            });
        if let Some((from, to, text, dashed)) = parsed
            && let (Some(fi), Some(ti)) = (ensure_actor(from, None), ensure_actor(to, None))
        {
            msgs.push(SeqMsg {
                from: fi,
                to: ti,
                text,
                dashed,
            });
        }
    }

    if ids.is_empty() {
        return render_fallback("sequenceDiagram", lines);
    }

    let mut out = vec!["┌─ mermaid sequenceDiagram ─".to_string()];
    let labels: Vec<String> = ids
        .iter()
        .map(|id| names.get(id).cloned().unwrap_or_else(|| id.clone()))
        .collect();
    out.push(format!(
        "│  {}",
        labels
            .iter()
            .map(|l| format!("[{l}]"))
            .collect::<Vec<_>>()
            .join("   ")
    ));
    out.push("│".to_string());
    for m in &msgs {
        let from = &labels[m.from];
        let to = &labels[m.to];
        let arrow = if m.dashed { "┄┄▶" } else { "──▶" };
        if m.text.is_empty() {
            out.push(format!("│  {from} {arrow} {to}"));
        } else {
            out.push(format!("│  {from} {arrow} {to}: {}", m.text));
        }
    }
    out.push("└───────────────────────────".to_string());
    out
}

fn render_fallback(header: &str, lines: &[&str]) -> Vec<String> {
    let mut out = vec![format!("┌─ mermaid: {header} ─")];
    for line in lines.iter().take(40) {
        out.push(format!("│  {line}"));
    }
    if lines.len() > 40 {
        out.push(format!("│  … {} more lines", lines.len() - 40));
    }
    out.push("└────────────────────────".to_string());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_flowchart_td_and_lr_with_labels() {
        let td =
            render_mermaid_ascii("flowchart TD\n  A[Start] -->|ok| B[Build]\n  B -.-> C[Deploy]");
        let joined = td.join("\n");
        assert!(joined.contains("mermaid flowchart (TD)"), "{joined}");
        assert!(joined.contains("│ Start │"), "{joined}");
        assert!(joined.contains("(ok)"), "{joined}");
        assert!(joined.contains("│ Build │"), "{joined}");
        assert!(joined.contains("│ Deploy │"), "{joined}");

        let lr = render_mermaid_ascii("graph LR\n  U[User] --> S[Server]");
        let lr_joined = lr.join("\n");
        assert!(
            lr_joined.contains("[ User ] ───▶ [ Server ]"),
            "{lr_joined}"
        );
    }

    #[test]
    fn renders_sequence_diagram() {
        let seq = render_mermaid_ascii(
            "sequenceDiagram\n  participant C as Client\n  participant S as Server\n  C->>S: Prompt\n  S-->>C: Stream",
        );
        let joined = seq.join("\n");
        assert!(joined.contains("[Client]   [Server]"), "{joined}");
        assert!(joined.contains("Client ──▶ Server: Prompt"), "{joined}");
        assert!(joined.contains("Server ┄┄▶ Client: Stream"), "{joined}");
    }
}
