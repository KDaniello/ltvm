//! Commands to cells: the way back from [`disassemble`](crate::disassemble).
//!
//! Each body becomes bits and references. A cell holds 1023 bits and four
//! references, and code is often longer. Then the last reference of the cell
//! leads to the rest: the machine goes there by itself.
//!
//! ```text
//! cell   push2 s0 s1 │ leq │ … │ sub          up to 1023 bits
//!          └─ the last reference: the next commands
//! ```
//!
//! Code that `pushcont` carries is written right into it if it is short. If it
//! is not, the instruction is written in its longer form, and at last in the
//! one that refers to a cell. So a body can be given with the shortest form.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm_cell::{
    Builder, CELL_BITS_MAX, CELL_REFS_MAX, CellId, Kind, Line, Tree, write_dictionary,
};

use crate::{
    code::{Body, BodyId, Code, Command, Data, End, Method, MethodId, Methods, Operand},
    error::Error,
    layout::Layout,
    op::Op,
    operand::{write_operand, write_run},
    operations::cell,
};

/// The forms of `pushcont` that carry the code, the shorter one first.
const PUSHES: [Op; 2] = [cell::PUSHCONT_SHORT, cell::PUSHCONT];

struct Assembler<'a> {
    code: &'a Code,
    builder: Builder,
    /// Where the data cells of the code are now.
    copied: BTreeMap<CellId, CellId>,
    /// Bodies that are written. If one does not fit into a cell, this is its
    /// first cell, which leads to the rest.
    done: BTreeMap<BodyId, Data>,
}

impl<'a> Assembler<'a> {
    /// Writes a body and, before it, all that it leads to.
    fn write_all(&mut self, start: BodyId) -> Result<(), Error> {
        let mut order = vec![start];
        let mut waiting = BTreeSet::new();
        while let Some(id) = order.last().copied() {
            if self.done.contains_key(&id) {
                order.pop();
                continue;
            }
            let body = self.body(id)?;
            let below: Vec<BodyId> = self
                .leads_to(body)?
                .into_iter()
                .filter(|below| !self.done.contains_key(below))
                .collect();
            if below.is_empty() {
                let written = self.write_body(body, CELL_BITS_MAX)?;
                self.done.insert(id, written);
            } else if waiting.insert(id) {
                order.extend(below);
            } else {
                return Err(Error::EndlessCode { body: id });
            }
        }
        Ok(())
    }

    fn body(&self, id: BodyId) -> Result<&'a Body, Error> {
        let code = self.code;
        let body = code.bodies.get(id.0);
        let body = body.expect("a body id is in its code");
        if body.end == End::Unknown {
            return Err(Error::UnknownCode { body: id });
        }
        Ok(body)
    }

    fn leads_to(&self, body: &Body) -> Result<Vec<BodyId>, Error> {
        let mut ids = Vec::new();
        for operand in body.commands.iter().flat_map(|command| &command.operands) {
            match operand {
                Operand::Code(id) => ids.push(*id),
                Operand::Methods => ids.extend(self.methods()?.1.iter().map(|method| method.body)),
                Operand::Number(_)
                | Operand::Stack(_)
                | Operand::Register(_)
                | Operand::Cell(_)
                | Operand::Slice(_) => {}
            }
        }
        if let End::Next(id) = body.end {
            ids.push(id);
        }
        Ok(ids)
    }

    fn methods(&self) -> Result<(usize, &'a [Method]), Error> {
        let code = self.code;
        match &code.methods {
            Methods::Found {
                key_bits,
                methods,
                unread,
            } if unread.is_empty() && !methods.is_empty() => Ok((*key_bits, methods)),
            Methods::Found { .. } | Methods::Absent | Methods::Unknown => {
                Err(Error::UnknownMethods)
            }
        }
    }
    /// Puts the commands into cells one after another. The first one has room
    /// for so many bits, and the last reference of each leads to the next.
    fn write_body(&mut self, body: &Body, room: usize) -> Result<Data, Error> {
        let mut parts = Vec::new();
        for command in &body.commands {
            parts.push(self.write_command(command)?);
        }
        let next = match body.end {
            End::Next(id) => Some(self.cell_of(id)?),
            End::Finished | End::Unknown => None,
        };
        let mut cells = split(parts, room, next);
        let mut last = cells.pop().unwrap_or_default();
        while let Some(mut before) = cells.pop() {
            before.refs.push(self.cell(&last)?);
            last = before;
        }
        Ok(last)
    }

    fn cell(&mut self, data: &Data) -> Result<CellId, Error> {
        let Data { bits, refs } = data;
        Ok(self.builder.add(Kind::Ordinary, bits, refs)?)
    }

    /// The cell of a body that is written already.
    fn cell_of(&mut self, id: BodyId) -> Result<CellId, Error> {
        let data = self.done.get(&id).cloned();
        self.cell(&data.expect("what a body leads to is written before it"))
    }

    fn write_command(&mut self, command: &Command) -> Result<Data, Error> {
        if let [Operand::Code(id)] = command.operands.as_slice()
            && PUSHES.contains(&command.op)
        {
            return self.write_push(command.op, *id);
        }
        let Command { op, operands } = command;
        if let Some(index) = op.misfit(operands) {
            return Err(Error::WrongOperand { op: *op, index });
        }
        let mut data = Data::default();
        data.bits
            .append(u64::from(op.code()), usize::from(op.bits()));
        for (layout, operand) in op.layout().iter().zip(operands) {
            self.write_operand(&mut data, *layout, operand)?;
        }
        Ok(data)
    }

    /// Writes the shortest form that has room for the code, but none shorter
    /// than the one that is given.
    fn write_push(&mut self, op: Op, id: BodyId) -> Result<Data, Error> {
        let code = self.done.get(&id).cloned();
        let code = code.expect("what a body leads to is written before it");
        for form in PUSHES.into_iter().skip_while(|form| *form != op) {
            let [Layout::Code(run)] = form.layout() else {
                unreachable!("these instructions carry code");
            };
            let mut data = Data::default();
            data.bits
                .append(u64::from(form.code()), usize::from(form.bits()));
            if write_run(&mut data, *run, &code).is_some() && data.bits.count() <= CELL_BITS_MAX {
                return Ok(data);
            }
        }
        let mut data = Data::default();
        let form = cell::PUSHREFCONT;
        data.bits
            .append(u64::from(form.code()), usize::from(form.bits()));
        data.refs.push(self.cell(&code)?);
        Ok(data)
    }

    /// Writes an operand that is known to fit, after the cells it refers to.
    fn write_operand(
        &mut self,
        data: &mut Data,
        layout: Layout,
        operand: &Operand,
    ) -> Result<(), Error> {
        match operand {
            Operand::Cell(id) => data.refs.push(self.copy(*id)?),
            Operand::Methods => data.refs.push(self.write_table()?),
            Operand::Code(id) => data.refs.push(self.cell_of(*id)?),
            Operand::Slice(own) => {
                let own = Operand::Slice(self.copy_data(own)?);
                write_operand(data, layout, &own).expect("the operand fits");
            }
            Operand::Number(_) | Operand::Stack(_) | Operand::Register(_) => {
                write_operand(data, layout, operand).expect("the operand fits");
            }
        }
        Ok(())
    }

    fn copy(&mut self, id: CellId) -> Result<CellId, Error> {
        let code = self.code;
        Ok(self.builder.copy(&code.cells, id, &mut self.copied)?)
    }

    fn copy_data(&mut self, data: &Data) -> Result<Data, Error> {
        let mut refs = Vec::new();
        for id in &data.refs {
            refs.push(self.copy(*id)?);
        }
        let bits = data.bits.clone();
        Ok(Data { bits, refs })
    }

    /// The dictionary of the methods. The code of each lies in the same cell as
    /// the end of its key.
    fn write_table(&mut self) -> Result<CellId, Error> {
        let (key_bits, methods) = self.methods()?;
        let room = CELL_BITS_MAX.saturating_sub(label_bits_max(key_bits));
        let mut lines = Vec::new();
        for Method { number, body } in methods {
            let Data { bits, refs } = self.write_body(self.body(*body)?, room)?;
            let key = key_of(*number, key_bits);
            lines.push(Line { key, bits, refs });
        }
        lines.sort_unstable_by_key(|line| line.key);
        let table = write_dictionary(&mut self.builder, &lines, key_bits)?;
        table.ok_or(Error::UnknownMethods)
    }
}

/// Puts the code of a contract into cells.
pub fn assemble(code: &Code) -> Result<Tree, Error> {
    let mut assembler = Assembler {
        code,
        builder: Builder::default(),
        copied: BTreeMap::new(),
        done: BTreeMap::new(),
    };
    assembler.write_all(code.entry)?;
    let root = assembler.cell_of(code.entry)?;
    Ok(assembler.builder.tree(root))
}

/// Fills cell after cell. A cell keeps a reference free for the next one, if
/// anything is still to come.
fn split(parts: Vec<Data>, room: usize, next: Option<CellId>) -> Vec<Data> {
    let mut cells = Vec::new();
    let mut cell = Data::default();
    let mut room = room;
    let mut left = parts.len();
    for part in parts {
        left -= 1;
        let is_followed = left > 0 || next.is_some();
        let refs = cell.refs.len() + part.refs.len() + usize::from(is_followed);
        let is_full = refs > CELL_REFS_MAX || cell.bits.count() + part.bits.count() > room;
        if is_full && cell != Data::default() {
            cells.push(core::mem::take(&mut cell));
            room = CELL_BITS_MAX;
        }
        cell.bits.extend(&part.bits);
        cell.refs.extend(part.refs);
    }
    cell.refs.extend(next);
    cells.push(cell);
    cells
}

/// The low bits of the number, as the machine cuts it to look for a key.
fn key_of(MethodId(number): MethodId, key_bits: usize) -> u64 {
    let spare = u32::try_from(64 - key_bits).expect("a key has no more than 64 bits");
    i64::from(number).cast_unsigned() & u64::MAX.unbounded_shr(spare)
}

/// No label of a dictionary takes more: two bits, a length and the whole key.
fn label_bits_max(key_bits: usize) -> usize {
    2 + usize::try_from(key_bits.bit_width()).expect("64 bits are few") + key_bits
}
