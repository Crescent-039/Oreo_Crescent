//! Artists supply functions, not a WebGPU module. Cap work *after inlining*
//! so a short chain of helper calls cannot amplify into an unbounded shader.
use super::MAX_SHADER;
use anyhow::{Result, bail, ensure};
use naga::{Block, Statement};
use std::collections::BTreeMap;

const PRELUDE: &str = include_str!("frame.wgsl");
const ENTRY: &str = include_str!("fragment.wgsl");

#[derive(Debug)]
pub struct Shader {
    pub source: String,
    pub scene: bool,
    pub underlay: bool,
    pub smooth: bool,
    pub auxiliary: bool,
    pub owners: bool,
    pub terrain: bool,
    pub cost: usize,
}

fn functions(source: &str) -> Result<Vec<String>> {
    ensure!(
        !source.is_empty() && source.len() <= MAX_SHADER,
        "shader must be 1..{MAX_SHADER} bytes"
    );
    // Strip // comments before scanning. No block comments, annotations,
    // top-level variables, resource declarations, attributes or Unicode
    // identifiers. Only the fixed entry points can touch private bindings.
    let mut depth = 0i32;
    let mut group = 0i32;
    let mut header = false;
    let mut names = Vec::new();
    let mut name = false;
    let mut complexity = 0;
    for (i, line) in source.lines().enumerate() {
        let line = line.split("//").next().unwrap_or("");
        ensure!(
            line.is_ascii() && !line.contains("/*") && !line.contains('@'),
            "line {}: only ASCII WGSL functions and // comments are allowed",
            i + 1
        );
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c.is_ascii_whitespace() {
                continue;
            }
            complexity += 1;
            if c.is_ascii_alphabetic() || c == '_' {
                let mut token = String::from(c);
                while let Some(x) = chars.next_if(|x| x.is_ascii_alphanumeric() || *x == '_') {
                    token.push(x);
                }
                ensure!(
                    !token.starts_with("pr_")
                        && !token.starts_with("Pr")
                        && !token.starts_with("texture")
                        && !token.starts_with("atomic")
                        && !token.starts_with("subgroup")
                        && !matches!(
                            token.as_str(),
                            "loop"
                                | "while"
                                | "for"
                                | "continuing"
                                | "array"
                                | "ptr"
                                | "override"
                                | "alias"
                                | "struct"
                                | "discard"
                                | "enable"
                                | "requires"
                                | "diagnostic"
                                | "const_assert"
                                | "workgroup"
                                | "storage"
                                | "private"
                                | "uniform"
                                | "dpdx"
                                | "dpdy"
                                | "fwidth"
                                | "switch"
                        ),
                    "line {}: {token} is outside the material interface",
                    i + 1
                );
                if depth == 0 && !header {
                    ensure!(token == "fn", "line {}: expected a function", i + 1);
                    header = true;
                    name = true;
                } else if name {
                    ensure!(
                        !token.starts_with("fx_"),
                        "fx_ functions belong to the engine"
                    );
                    names.push(token);
                    name = false;
                }
            } else {
                ensure!(
                    depth > 0 || header,
                    "line {}: unexpected token outside function",
                    i + 1
                );
                match c {
                    '{' => {
                        depth += 1;
                        header = false;
                        complexity = 0;
                    }
                    '}' => {
                        depth -= 1;
                        complexity = 0;
                    }
                    '(' | '[' => group += 1,
                    ')' | ']' => group -= 1,
                    ';' => complexity = 0,
                    _ => {}
                }
            }
            ensure!(
                (0..=16).contains(&depth) && (0..=24).contains(&group) && complexity <= 256,
                "line {}: unmatched delimiter or overly complex statement",
                i + 1
            );
        }
    }
    ensure!(
        group == 0
            && depth == 0
            && !header
            && names.len() <= 24
            && names.iter().any(|n| n == "shade"),
        "provide fn shade(f: Fx) -> vec4f and at most 23 helpers"
    );
    Ok(names)
}

fn count(block: &Block, prior: &BTreeMap<usize, usize>) -> Result<usize> {
    let mut sum = 0usize;
    for s in block {
        let extra = match s {
            Statement::Call { function, .. } => *prior
                .get(&function.index())
                .ok_or_else(|| anyhow::anyhow!("non-local call"))?,
            Statement::If { accept, reject, .. } => {
                count(accept, prior)?.saturating_add(count(reject, prior)?)
            }
            Statement::Block(b) => count(b, prior)?,
            Statement::Loop { .. } | Statement::Switch { .. } => {
                bail!("loops and switches are not supported")
            }
            _ => 0,
        };
        sum = sum.saturating_add(extra).saturating_add(1);
    }
    Ok(sum)
}

pub fn compile(body: &str) -> Result<Shader> {
    let names = functions(body)?;
    let source = [PRELUDE, "\n", body, "\n", ENTRY].concat();
    let module = naga::front::wgsl::parse_str(&source).map_err(|e| {
        anyhow::anyhow!(
            "WGSL (artist begins at line {})\n{}",
            PRELUDE.lines().count() + 2,
            e.emit_to_string(&source)
        )
    })?;
    ensure!(
        module.entry_points.len() == 2 && module.global_variables.len() == 11,
        "unexpected resource or entry point"
    );
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .map_err(|e| {
        anyhow::anyhow!(
            "WGSL validation (artist begins at line {})\n{}",
            PRELUDE.lines().count() + 2,
            e.emit_to_string(&source)
        )
    })?;
    let mut costs = BTreeMap::new();
    let mut cost = 0usize;
    for (h, fun) in module.functions.iter() {
        let n = fun
            .expressions
            .len()
            .saturating_add(count(&fun.body, &costs)?);
        if let Some(name) = &fun.name
            && names.contains(name)
        {
            ensure!(n <= 8192, "{name} expands beyond the shader work limit");
            cost = cost.max(n);
        }
        costs.insert(h.index(), n);
    }
    // Only actual identifiers request extra frame inputs. Do not charge
    // comments (including inactive shader examples) or longer local names.
    let uses = |needle: &str| {
        body.lines().any(|line| {
            line.split("//")
                .next()
                .unwrap_or_default()
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .any(|token| token == needle)
        })
    };
    Ok(Shader {
        source,
        scene: uses("fx_scene"),
        underlay: uses("fx_underlay"),
        smooth: uses("fx_smooth_image"),
        auxiliary: uses("fx_aux") || uses("fx_aux_frame"),
        owners: uses("fx_object") || uses("fx_target"),
        terrain: uses("fx_terrain"),
        cost,
    })
}
