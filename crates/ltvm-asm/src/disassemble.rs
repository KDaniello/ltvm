//! Cells to commands.
//!
//! Not every cell holds code: some hold a method table or plain data, and
//! from the outside they look alike. So cells are not read one after another.
//! Reading starts at the root, which is code, and goes only where the
//! commands themselves lead.
//!
//! ```text
//! cell 0   ff00f4a413f4bcf2c80b     setcp 0, dictpushconst, dictigetjmpz, throwarg 11
//!            │ dictpushconst takes a reference, dictigetjmpz jumps by it:
//!            ▼ the cell is a method table
//! cell 1   d3 5301bbf2e064a1        method 0: push2 s0 s1, leq, throwifnot 100, sub
//! ```
//!
//! Nothing here fails. Code that is not understood ends its body with
//! [`End::Unknown`], cells of a table that are not understood are named in
//! [`Methods::Found`], and everything else stays.

use alloc::{collections::BTreeMap, vec, vec::Vec};

use ltvm_cell::{CellId, Kind, Limit, Slice, Span, Tree, read_dictionary};

use crate::{
    code::{Body, BodyId, Code, Command, Data, End, Method, MethodId, Methods, Operand, Register},
    int::Int,
    layout::{Field, LONG_LENGTH_BITS, Layout, REGISTER_BITS, Run, TEXT_LENGTH_BITS, long_bits},
    op::{Op, WINDOW_BITS},
    operations::{self, dictionary},
    origin::{Origin, Origins},
};

/// Far more than a contract has. It stops tables made to be endless.
const METHODS_MAX: Limit = Limit(1 << 16);
/// As many as a [`MethodId`] holds. The compilers write 19.
const METHOD_BITS_MAX: usize = 32;
/// The instructions that find code in a dictionary and run it.
const TABLE_JUMPS: [Op; 11] = [
    dictionary::DICTIGETJMP,
    dictionary::DICTUGETJMP,
    dictionary::DICTIGETEXEC,
    dictionary::DICTUGETEXEC,
    dictionary::DICTIGETJMPZ,
    dictionary::DICTUGETJMPZ,
    dictionary::DICTIGETEXECZ,
    dictionary::DICTUGETEXECZ,
    dictionary::PFXDICTGETJMP,
    dictionary::PFXDICTGETEXEC,
    dictionary::PFXDICTSWITCH,
];
/// The machine has registers `c0` to `c5` and `c7`.
const NO_REGISTER: u8 = 6;

/// Every piece of code met so far. It is both the list of what is left to
/// read and the numbering: piece 3 becomes body 3.
struct Pieces<'a> {
    tree: &'a Tree,
    list: Vec<Piece<'a>>,
    /// The numbers by place, to know a piece that is met again.
    known: BTreeMap<Place, BodyId>,
}

/// Where a piece of code lies. It need not take its cell whole: a method table
/// keeps the number of a method and its code in the same bits, and an
/// instruction can carry code in the middle of other code.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    cell: CellId,
    bits: Span,
    refs: Span,
}

/// Code that is not read yet.
#[derive(Clone, Copy)]
struct Piece<'a> {
    place: Place,
    slice: Slice<'a>,
}

/// The method table, and the cell that holds it.
struct Table {
    root: CellId,
    key_bits: Int,
    methods: Methods,
}

/// An operand of a command that may turn out to be cut short. Its code must not
/// be a piece before that is known.
enum Part<'a> {
    Ready(Operand),
    Data(Slice<'a>),
    Code(Slice<'a>),
    CodeRef(CellId),
}

impl<'a> Pieces<'a> {
    /// Code that takes the whole cell.
    fn add_cell(&mut self, cell: CellId) -> BodyId {
        self.add(cell, Slice::new(self.tree.cell(cell)))
    }

    /// Code that is a slice of the cell. If it was met before, it keeps its
    /// number and is not read again.
    fn add(&mut self, cell: CellId, slice: Slice<'a>) -> BodyId {
        let place = place_of(cell, slice);
        if let Some(id) = self.known.get(&place) {
            return *id;
        }
        let id = BodyId(self.list.len());
        self.known.insert(place, id);
        self.list.push(Piece { place, slice });
        id
    }

    /// The operand of a command that is whole and lies in this cell.
    fn finish(&mut self, cell: CellId, part: Part<'a>) -> Operand {
        match part {
            Part::Ready(operand) => operand,
            Part::Data(slice) => Operand::Slice(data_of(slice)),
            Part::Code(slice) => Operand::Code(self.add(cell, slice)),
            Part::CodeRef(cell) => Operand::Code(self.add_cell(cell)),
        }
    }
}

/// Takes the code of a contract apart, starting from the root of the tree. The
/// first method table met on the way is the table of the contract.
#[must_use]
pub fn disassemble(tree: Tree) -> Code {
    let (code, _) = read_code(tree);
    code
}

/// The same, and where each command lies. The machine names that place in its
/// log before it runs the command.
#[must_use]
pub fn disassemble_with_origins(tree: Tree) -> (Code, Origins) {
    let (code, starts) = read_code(tree);
    let hashes = code.cells.hashes();
    let bodies = starts.into_iter().map(|(cell, starts)| {
        let origin = |bit| hashes.get(&cell).map(|cell| Origin { cell: *cell, bit });
        starts.into_iter().map(origin).collect()
    });
    let origins = Origins::new(bodies.collect());
    (code, origins)
}

/// The code, and for each body its cell and the first bit of every command.
fn read_code(tree: Tree) -> (Code, Vec<(CellId, Vec<usize>)>) {
    let mut pieces = Pieces {
        tree: &tree,
        list: Vec::new(),
        known: BTreeMap::new(),
    };
    let entry = pieces.add_cell(tree.root());
    let mut found: Option<Table> = None;
    let mut bodies: Vec<Body> = Vec::new();
    let mut starts = Vec::new();
    // Reading a piece may add new ones, so the list is over only when there
    // are as many bodies as pieces.
    while let Some(piece) = pieces.list.get(bodies.len()).copied() {
        let (body, own_starts) = read_body(&mut pieces, piece);
        starts.push((piece.place.cell, own_starts));
        if found.is_none() {
            found = find_methods(&mut pieces, &body);
        }
        bodies.push(body);
    }
    let is_understood = bodies.iter().all(|body| body.end != End::Unknown);
    if let Some(table) = &found {
        name_table(&mut bodies, table);
    }
    let methods = match found {
        Some(table) => table.methods,
        None if is_understood && !bodies.iter().any(jumps_by_table) => Methods::Absent,
        None => Methods::Unknown,
    };
    let code = Code {
        cells: tree.into_cells(),
        bodies,
        entry,
        methods,
    };
    (code, starts)
}

/// Whether the code goes to a place found in a dictionary.
fn jumps_by_table(body: &Body) -> bool {
    body.commands
        .iter()
        .any(|command| TABLE_JUMPS.contains(&command.op))
}

/// Every command of a piece, until its bits are over or are not understood, and
/// the bits of the cell at which the commands start.
fn read_body<'a>(pieces: &mut Pieces<'a>, piece: Piece<'a>) -> (Body, Vec<usize>) {
    let Piece { place, mut slice } = piece;
    // An exotic cell holds a hash, not code.
    let is_code = pieces.tree.cell(place.cell).kind() == Kind::Ordinary;
    let mut commands = Vec::new();
    let mut starts = Vec::new();
    let mut parts = Vec::new();
    while is_code && let (start, Some(op)) = (slice.bits().start, decode(&mut slice, &mut parts)) {
        starts.push(start);
        let operands = parts.drain(..).map(|part| pieces.finish(place.cell, part));
        let operands = operands.collect();
        commands.push(Command { op, operands });
    }
    let end = if slice.bits_left() > 0 {
        End::Unknown
    } else if let Some(cell) = slice.take_ref() {
        End::Next(pieces.add_cell(cell))
    } else {
        End::Finished
    };
    (Body { commands, end }, starts)
}

/// Takes one command, and puts its operands into the empty list. If it is not
/// understood, nothing is taken, and the bits left tell that from the end of the code.
fn decode<'a>(slice: &mut Slice<'a>, parts: &mut Vec<Part<'a>>) -> Option<Op> {
    let mut ahead = *slice;
    let op = find_op(ahead)?;
    ahead.take(usize::from(op.bits()))?;
    for layout in op.layout() {
        let part = read_operand(&mut ahead, *layout, parts.last())?;
        parts.push(part);
    }
    *slice = ahead;
    Some(op)
}

/// Tells an instruction by the next bits, as the machine does. Near the end
/// the missing bits count as zeros, so what is found may be cut short.
fn find_op(slice: Slice<'_>) -> Option<Op> {
    let window_bits = usize::from(WINDOW_BITS);
    let present = slice.bits_left().min(window_bits);
    let bits = slice.peek(present)? << (window_bits - present);
    let window = u32::try_from(bits).expect("24 bits fit into 32");
    operations::find(window)
}

/// Takes what the layout tells to take. The limits of a number are not checked
/// here: the instruction would not have been found outside them.
fn read_operand<'a>(
    slice: &mut Slice<'a>,
    layout: Layout,
    before: Option<&Part<'a>>,
) -> Option<Part<'a>> {
    let operand = match layout {
        Layout::Number(field) => Operand::Number(read_field(slice, field)?.into()),
        Layout::Long => Operand::Number(read_long(slice)?),
        Layout::Stack(field) => Operand::Stack(read_place(slice, field)?),
        Layout::Deeper(field) => {
            let place = read_place(slice, field)?;
            let is_deeper =
                matches!(before, Some(Part::Ready(Operand::Stack(upper))) if *upper < place);
            is_deeper.then_some(Operand::Stack(place))?
        }
        Layout::Register => Operand::Register(read_register(slice)?),
        Layout::Cell => Operand::Cell(slice.take_ref()?),
        Layout::CodeRef => return Some(Part::CodeRef(slice.take_ref()?)),
        Layout::Data(run) => return Some(Part::Data(read_data(slice, run)?)),
        Layout::Code(run) => return Some(Part::Code(read_run(slice, run)?)),
        Layout::Text => return Some(Part::Data(read_text(slice)?)),
    };
    Some(Part::Ready(operand))
}

/// Takes the bits and turns them into what they mean.
fn read_field(slice: &mut Slice<'_>, field: Field) -> Option<i64> {
    let written = slice.take(usize::from(field.bits))?;
    let written = u32::try_from(written).expect("the table keeps fields short");
    Some(field.meaning(written))
}

fn read_place(slice: &mut Slice<'_>, field: Field) -> Option<i16> {
    let place = read_field(slice, field)?;
    Some(i16::try_from(place).expect("the table keeps places short"))
}

/// Takes a length and then a number of that length, piece by piece.
fn read_long(slice: &mut Slice<'_>) -> Option<Int> {
    let length = slice.take(usize::from(LONG_LENGTH_BITS))?;
    let mut left = long_bits(u16::try_from(length).expect("5 bits are few"));
    let is_negative = slice.peek(1)? == 1;
    let mut number = Int::from(if is_negative { -1 } else { 0 });
    while left > 0 {
        let count = left.min(64);
        number = number.append(slice.take(usize::from(count))?, u32::from(count));
        left -= count;
    }
    Some(number)
}

fn read_register(slice: &mut Slice<'_>) -> Option<Register> {
    let number = slice.take(usize::from(REGISTER_BITS))?;
    let number = u8::try_from(number).expect("4 bits are few");
    (number != NO_REGISTER).then_some(Register(number))
}

/// Data without the marker of its end. If the length is told exactly, there is
/// no marker.
fn read_data<'a>(slice: &mut Slice<'a>, run: Run) -> Option<Slice<'a>> {
    let data = read_run(slice, run)?;
    Some(if run.extra == 0 {
        data
    } else {
        data.without_marker()
    })
}

/// Takes a number of references, a number of bytes, and then all that they
/// count.
fn read_run<'a>(slice: &mut Slice<'a>, run: Run) -> Option<Slice<'a>> {
    let refs = match run.refs {
        Some(field) => read_field(slice, field)?,
        None => 0,
    };
    let refs = usize::try_from(refs).expect("a count is not negative");
    let bytes = slice.take(usize::from(run.length_bits))?;
    let bytes = usize::try_from(bytes).expect("7 bits are few");
    slice.take_slice(bytes * 8 + usize::from(run.extra), refs)
}

fn read_text<'a>(slice: &mut Slice<'a>) -> Option<Slice<'a>> {
    let bytes = slice.take(usize::from(TEXT_LENGTH_BITS))?;
    let bytes = usize::try_from(bytes).expect("4 bits are few");
    slice.take_slice((bytes + 1) * 8, 0)
}

/// The method table, if the body jumps by one: a dictionary written into the
/// code and a jump by a key right after it. The machine knows nothing of
/// method tables, but the compilers write them so.
fn find_methods(pieces: &mut Pieces<'_>, body: &Body) -> Option<Table> {
    let push = body.commands.windows(2).find_map(|pair| match pair {
        [push, jump]
            if push.op == dictionary::DICTPUSHCONST
                && [dictionary::DICTIGETJMPZ, dictionary::DICTIGETJMP].contains(&jump.op) =>
        {
            Some(push)
        }
        _ => None,
    })?;
    let [Operand::Cell(root), Operand::Number(key_bits)] = push.operands.as_slice() else {
        unreachable!("dictpushconst has a cell and a number");
    };
    let length = key_bits.to_i64().expect("10 bits are few");
    let length = usize::try_from(length).expect("a length is not negative");
    Some(Table {
        root: *root,
        key_bits: *key_bits,
        methods: read_methods(pieces, *root, length),
    })
}

/// Puts the name of the table where the commands take its cell. If the keys
/// are read with another length, the same cell is another dictionary.
fn name_table(bodies: &mut [Body], table: &Table) {
    let pushes = bodies.iter_mut().flat_map(|body| &mut body.commands);
    for push in pushes.filter(|command| command.op == dictionary::DICTPUSHCONST) {
        if let [cell, Operand::Number(key_bits)] = push.operands.as_mut_slice()
            && *cell == Operand::Cell(table.root)
            && *key_bits == table.key_bits
        {
            *cell = Operand::Methods;
        }
    }
}

/// Every line of the table, with the code behind it left to be read later. If
/// the numbers are too long for a [`MethodId`], the whole table is unread.
fn read_methods(pieces: &mut Pieces<'_>, root: CellId, key_bits: usize) -> Methods {
    if key_bits > METHOD_BITS_MAX {
        return Methods::Found {
            key_bits,
            methods: Vec::new(),
            unread: vec![root],
        };
    }
    let table = read_dictionary(pieces.tree, root, key_bits, METHODS_MAX);
    let methods = table.entries.into_iter().map(|entry| Method {
        number: method_id(entry.key, key_bits),
        body: pieces.add(entry.cell, entry.value),
    });
    Methods::Found {
        key_bits,
        methods: methods.collect(),
        unread: table.unread,
    }
}

/// The number of a method has a sign, and the key keeps only its low bits.
fn method_id(key: u64, key_bits: usize) -> MethodId {
    let spare = u64::BITS - u32::try_from(key_bits).expect("a key is short");
    let number = key.unbounded_shl(spare).cast_signed().unbounded_shr(spare);
    MethodId(i32::try_from(number).expect("a key has no more than 32 bits"))
}

fn data_of(mut slice: Slice<'_>) -> Data {
    let bits = slice.to_bits();
    let refs = core::iter::from_fn(|| slice.take_ref()).collect();
    Data { bits, refs }
}

fn place_of(cell: CellId, slice: Slice<'_>) -> Place {
    Place {
        cell,
        bits: slice.bits(),
        refs: slice.refs(),
    }
}
