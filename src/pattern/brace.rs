use crate::{BRACE_EXPANSION_LIMIT, CompileError};

use super::{CompiledPattern, PatternBuilder, Token, parse_token};

// Forward branches share their suffix. Parsing and enumeration both use
// explicit stacks, so brace nesting never consumes the call stack.
enum Instruction {
    Token(Token),
    Split(usize),
    Jump(usize),
    Continue,
}

struct Group {
    opening: usize,
    offset: usize,
    jumps: Vec<usize>,
    completed: usize,
    branch: usize,
}

pub(crate) fn compile(pattern: &str) -> Result<Vec<CompiledPattern>, CompileError> {
    if !pattern.contains(['{', '}']) {
        return Ok(vec![CompiledPattern::compile(pattern)?]);
    }

    let mut chars = pattern.char_indices().peekable();
    let mut program = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut alternatives = 1;

    while let Some((offset, ch)) = chars.next() {
        match (ch, groups.last_mut()) {
            ('{', _) => {
                groups.push(Group {
                    opening: program.len(),
                    offset,
                    jumps: Vec::new(),
                    completed: 0,
                    branch: 1,
                });
                program.push(Instruction::Token(Token::Literal('{')));
            }
            (',', Some(group)) => {
                group.completed += group.branch;
                // The next branch contributes at least one alternative.
                enforce_limit(group.completed + 1, group.offset)?;
                group.branch = 1;

                let jump = program.len();
                let next_branch = jump + 1;
                let previous_branch = group.jumps.last().map_or(group.opening, |jump| jump + 1);
                if let Some(instruction) = program.get_mut(previous_branch) {
                    *instruction = Instruction::Split(next_branch);
                }
                group.jumps.push(jump);
                program.push(Instruction::Jump(0));
                program.push(Instruction::Continue);
            }
            ('}', _) => {
                let group = groups
                    .pop()
                    .ok_or(CompileError::UnexpectedClosingBrace { offset })?;
                if group.jumps.is_empty() {
                    program.push(Instruction::Token(Token::Literal('}')));
                }
                let end = program.len();
                for jump in group.jumps {
                    if let Some(instruction) = program.get_mut(jump) {
                        *instruction = Instruction::Jump(end);
                    }
                }

                let enclosing = match groups.last_mut() {
                    Some(parent) => &mut parent.branch,
                    None => &mut alternatives,
                };
                *enclosing = enclosing.saturating_mul(group.completed + group.branch);
                enforce_limit(*enclosing, group.offset)?;
            }
            _ => program.push(Instruction::Token(parse_token(&mut chars, offset, ch)?)),
        }
    }

    if let Some(group) = groups.last() {
        return Err(CompileError::UnclosedBrace {
            offset: group.offset,
        });
    }
    Ok(expand(&program, alternatives))
}

fn enforce_limit(count: usize, offset: usize) -> Result<(), CompileError> {
    if count > BRACE_EXPANSION_LIMIT {
        return Err(CompileError::ExpansionLimitExceeded {
            offset,
            limit: BRACE_EXPANSION_LIMIT,
        });
    }
    Ok(())
}

fn expand(program: &[Instruction], alternatives: usize) -> Vec<CompiledPattern> {
    let mut compiled = Vec::with_capacity(alternatives);
    let mut tokens = Vec::new();
    let mut pending = Vec::new();
    let mut cursor = 0;
    loop {
        while let Some(instruction) = program.get(cursor) {
            match instruction {
                Instruction::Token(token) => tokens.push(token),
                Instruction::Split(next) => pending.push((*next, tokens.len())),
                Instruction::Jump(end) => {
                    cursor = *end;
                    continue;
                }
                Instruction::Continue => {}
            }
            cursor += 1;
        }

        let mut builder = PatternBuilder::default();
        for &token in &tokens {
            builder.push(token.clone());
        }
        compiled.push(builder.finish());

        match pending.pop() {
            Some((next, prefix_len)) => {
                cursor = next;
                tokens.truncate(prefix_len);
            }
            None => return compiled,
        }
    }
}
