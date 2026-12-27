//! Blocks to pieces of code that contain each other.
//!
//! TVM cannot jump to a block. It can only run a piece of code that lies on
//! the stack or in a cell. When the code is over, the machine goes to `c0`,
//! and that is the cheapest jump there is. So at every place it is known what
//! `c0` leads to:
//!
//! | Where                       | The end of the code leads to         |
//! |-----------------------------|--------------------------------------|
//! | in a function               | the one who called it                |
//! | in a loop                   | the start of the loop                |
//! | in the arms of a fork       | the block where they meet            |
//!
//! All other jumps are written so:
//!
//! - A block that only one way leads to is written right there.
//! - A block that many ways lead to is a cell of its own, and each of them ends
//!   with a reference to it. A short one is written anew in each place.
//!
//! The blocks are written from the last one to the first, so what a block
//! leads to is always written before it.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use ltvm::{BlockId, FunctionId};
use ltvm_asm::{Body, BodyId, Command, End, Op, Operand, arithmetic, cell, control};

use crate::{
    command::goes_on,
    graph::Graph,
    native::{Native, Natives},
    place::{Code, Edge, Leave, Placed, Step},
};

/// A block no longer than this is written anew wherever it is needed. To load
/// a cell costs 100, and to run a bit of code costs 1.
pub(crate) const COPIED_BITS_MAX: usize = 100;
/// A `pushcont` costs the same however much code it carries, and code in a cell
/// of its own costs 100 more when it runs. So all is carried that fits into
/// one cell with the code around it.
const CELL_BITS: usize = 1000;
/// In one search for the block where a fork meets, no more are looked at.
const ARMS_MAX: usize = 1 << 12;

/// Bodies of the whole contract.
pub(crate) struct Bodies {
    pub(crate) list: Vec<Body>,
    /// How long each of them is, with all the code that it carries.
    bits: Vec<usize>,
    /// How long each function may be to stand where it is called. The first bodies
    /// are the functions, by their numbers.
    standing: Vec<usize>,
    empty: Option<BodyId>,
}

/// Code from some place on to its end.
#[derive(Clone, Default)]
struct Piece {
    /// The last one first: code is put before what is there.
    steps: Vec<Command>,
    next: Option<BodyId>,
    bits: usize,
    /// How many of them lie in the cell that the code starts in.
    cell_bits: usize,
    /// Whether it is an arm that few turns of a loop come to.
    is_rare: bool,
}

struct Shaper<'a> {
    graph: &'a Graph,
    natives: &'a Natives,
    placed: &'a BTreeMap<BlockId, &'a Placed>,
    bodies: &'a mut Bodies,
    /// For each fork whose arms come back, the block where they meet.
    meetings: BTreeMap<BlockId, BlockId>,
    /// What the end of the code leads to in each block, if it is not the
    /// caller of the function.
    returns: BTreeMap<BlockId, BlockId>,
    pieces: BTreeMap<BlockId, Piece>,
    /// Blocks that have a body of their own.
    cells: BTreeMap<BlockId, BodyId>,
}

impl Bodies {
    /// Keeps a place for each function. It is told how long each may be to stand
    /// where it is called.
    pub(crate) fn new(standing: Vec<usize>) -> Self {
        let body = Body {
            commands: vec![],
            end: End::Finished,
        };
        Self {
            list: vec![body; standing.len()],
            bits: vec![0; standing.len()],
            standing,
            empty: None,
        }
    }

    pub(crate) fn add(&mut self, body: Body) -> BodyId {
        self.bits.push(self.length_of(&body));
        self.list.push(body);
        BodyId(self.list.len() - 1)
    }

    /// Puts the body of a function to its place.
    pub(crate) fn set(&mut self, FunctionId(id): FunctionId, body: Body) {
        let length = self.length_of(&body);
        if let (Some(bits), Some(own)) = (self.bits.get_mut(id), self.list.get_mut(id)) {
            *bits = length;
            *own = body;
        }
    }

    fn length_of(&self, body: &Body) -> usize {
        let bits = body.commands.iter().map(|command| self.bits_of(command));
        bits.sum()
    }

    /// Whether a function can stand where it is called, if there is room for so many
    /// bits. A short one always can.
    fn can_stand(&self, id: BodyId, room: usize) -> bool {
        let is_whole = |body: &Body| body.end == End::Finished && !body.commands.is_empty();
        let bits = self.bits.get(id.0).copied().unwrap_or(usize::MAX);
        let most = self.standing.get(id.0).copied().unwrap_or(0);
        let has_room = bits <= COPIED_BITS_MAX || bits <= most.min(room);
        has_room && self.list.get(id.0).is_some_and(is_whole)
    }

    /// Its commands, if they need not know that it was called.
    fn plain(&self, id: BodyId) -> Option<&[Command]> {
        let commands = self.list.get(id.0)?.commands.as_slice();
        commands.iter().all(goes_on).then_some(commands)
    }

    /// The bits of a command and of the code in it.
    fn bits_of(&self, command: &Command) -> usize {
        let inner = match command.operands.as_slice() {
            [Operand::Code(body)] if command.op == cell::PUSHCONT_SHORT => {
                self.bits.get(body.0).copied().unwrap_or(0)
            }
            _ => 0,
        };
        command.bits() + inner
    }

    fn empty(&mut self) -> BodyId {
        if let Some(id) = self.empty {
            return id;
        }
        let id = self.add(Body {
            commands: vec![],
            end: End::Finished,
        });
        self.empty = Some(id);
        id
    }
}

impl Piece {
    fn into_body(self) -> Body {
        let mut commands = self.steps;
        commands.reverse();
        let end = self.next.map_or(End::Finished, End::Next);
        Body { commands, end }
    }

    fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.next.is_none()
    }
}

impl Shaper<'_> {
    /// Finds out for each block what `c0` holds there. Goes from the first
    /// block on, so the blocks above are always done.
    fn find_returns(&mut self) {
        for id in &self.graph.order {
            let above = self.graph.above(*id);
            let mut here = above.and_then(|above| {
                let is_meeting = self.meetings.get(&above) == Some(id);
                let in_arm = self.meetings.get(&above).filter(|_| !is_meeting);
                in_arm.or_else(|| self.returns.get(&above)).copied()
            });
            // On the way out of a loop the function puts its own c0 back.
            while let Some(first) = here
                && let Some(body) = self.graph.loops.get(&first)
                && !body.contains(id)
            {
                here = self.outside(first);
            }
            if self.graph.loops.contains_key(id) {
                here = Some(*id);
            }
            if let Some(first) = here {
                self.returns.insert(*id, first);
            }
            if let Some(meeting) = self.find_meeting(*id) {
                self.meetings.insert(*id, meeting);
            }
        }
    }

    /// What `c0` holds before a loop is begun.
    fn outside(&self, first: BlockId) -> Option<BlockId> {
        let start = self.graph.above(first)?;
        self.returns.get(&start).copied()
    }

    /// The block where both ways of a fork meet, if nothing between leads
    /// elsewhere.
    fn find_meeting(&self, id: BlockId) -> Option<BlockId> {
        let Leave::Fork { yes, no } = &self.placed.get(&id)?.leave else {
            return None;
        };
        if self.natives.ended_by(id).is_some() {
            return None;
        }
        let candidates = self.graph.order.iter().filter(|block| {
            let before = self.graph.before(**block).len();
            before > 1 && self.graph.above(**block) == Some(id)
        });
        // No arm comes to a handler: an error leads there.
        let handlers: BTreeSet<BlockId> = self.graph.handlers.values().copied().collect();
        let candidates = candidates.filter(|block| !handlers.contains(block));
        let mut candidates = candidates.copied();
        let meeting = candidates.next().filter(|_| candidates.next().is_none())?;
        if self.graph.loops.contains_key(&meeting) || self.is_short_end(meeting) {
            return None;
        }
        let mut seen = BTreeSet::new();
        let mut left = vec![yes.to, no.to];
        while let Some(block) = left.pop() {
            if block == meeting || !seen.insert(block) {
                continue;
            }
            let leaves = matches!(self.placed.get(&block)?.leave, Leave::Return);
            let is_inside = self.graph.dominates(id, block) && block != id;
            if leaves || !is_inside || seen.len() > ARMS_MAX || self.returns_alt(block) {
                return None;
            }
            // A handler that was set before the fork does not return to the arms.
            let handler = self.graph.handlers.get(&block);
            let known = handler.filter(|to| self.graph.handlers.get(&id) == Some(to));
            let after = self.graph.after(block).iter();
            left.extend(after.filter(|to| Some(*to) != known));
        }
        Some(meeting)
    }

    /// Whether the code ends soon after this block starts. Then each arm does it
    /// on its own, and none has to come back. A turn of a loop ends like a
    /// function.
    fn is_short_end(&self, id: BlockId) -> bool {
        self.placed.get(&id).is_some_and(|placed| {
            let nothing: &[Step] = &[];
            let last = match &placed.leave {
                Leave::Return | Leave::Never => Some(nothing),
                Leave::Goto(edge) => {
                    let is_loop = self.graph.loops.contains_key(&edge.to);
                    let is_turn = is_loop && self.graph.is_back(id, edge.to);
                    is_turn.then_some(edge.steps.as_slice())
                }
                Leave::Fork { .. } => self.natives.ended_by(id).map(|_| nothing),
            };
            let bits = |step: &Step| match step {
                Step::Command(command) => command.bits(),
                Step::Shift(shift) => shift.bits(),
                Step::Push(_) | Step::Call(_) => COPIED_BITS_MAX,
            };
            last.is_some_and(|last| {
                let bits = placed.steps.iter().chain(last).map(bits);
                bits.sum::<usize>() <= COPIED_BITS_MAX
            })
        })
    }

    /// Whether the block leaves the function by its last command.
    fn returns_alt(&self, id: BlockId) -> bool {
        let last = self.placed.get(&id).and_then(|placed| placed.steps.last());
        let Some(Step::Command(command)) = last else {
            return false;
        };
        [
            control::RETALT,
            control::JMPX,
            ltvm_asm::dictionary::DICTIGETJMPZ,
        ]
        .contains(&command.op)
    }

    fn write_block(&mut self, id: BlockId) -> Piece {
        let placed = self.placed.get(&id).expect("every block is placed");
        let ended = self.natives.ended_by(id);
        let mut steps = placed.steps.as_slice();
        let mut piece = match &placed.leave {
            Leave::Return | Leave::Never => Piece::default(),
            Leave::Goto(edge) => self.write_way(id, edge),
            Leave::Fork { yes, no } => match ended {
                Some((first, native)) => {
                    let is_right = is_right_way(self.graph, first, native, yes);
                    let mut piece = Piece::default();
                    if !is_right {
                        steps = self.put_opposite(&mut piece, steps);
                    }
                    piece
                }
                None => self.write_fork(id, yes, no),
            },
        };
        self.put_all(&mut piece, steps);
        piece
    }

    fn put_all(&mut self, piece: &mut Piece, steps: &[Step]) {
        for step in steps.iter().rev() {
            match step {
                Step::Command(command) => self.put(piece, Command::clone(command)),
                Step::Shift(shift) => self.put(piece, shift.command()),
                Step::Push(code) => {
                    let body = match code {
                        Code::Block(id) => self.cell_of(*id),
                        Code::Function(id) => BodyId(id.0),
                        Code::Nothing => self.bodies.empty(),
                    };
                    self.put(piece, with_code(cell::PUSHCONT_SHORT, body));
                }
                Step::Call(FunctionId(id)) => self.put_call(piece, BodyId(*id)),
            }
        }
    }

    /// The function stands where it is called, or lies in a cell of its own. To
    /// begin the next cell costs less than that, so the first way needs no room.
    fn put_call(&self, piece: &mut Piece, body: BodyId) {
        if let Some(commands) = self.bodies.plain(body)
            && self.bodies.can_stand(body, usize::MAX)
        {
            for command in commands.iter().rev() {
                self.put(piece, command.clone());
            }
        } else if self
            .bodies
            .can_stand(body, CELL_BITS.saturating_sub(piece.cell_bits))
        {
            self.put(piece, bare(control::EXECUTE));
            self.put(piece, with_code(cell::PUSHCONT_SHORT, body));
        } else {
            self.put(piece, with_code(control::CALLREF, body));
        }
    }

    /// The code from the way out of a block on.
    fn write_way(&mut self, from: BlockId, edge: &Edge) -> Piece {
        let mut piece = self.write_target(from, edge.to);
        self.put_all(&mut piece, &edge.steps);
        piece
    }

    fn write_target(&mut self, from: BlockId, to: BlockId) -> Piece {
        let is_loop = self.graph.loops.contains_key(&to);
        let is_turn = is_loop && self.graph.is_back(from, to);
        if is_turn || self.return_on_way(from, to) == Some(to) {
            return Piece::default();
        }
        if let Some(native) = self.natives.of(to) {
            return self.write_native(to, native);
        }
        if is_loop {
            let body = self.cell_of(to);
            let mut piece = Piece::default();
            self.put(&mut piece, bare(control::AGAIN));
            self.put(&mut piece, with_code(self.form_of(body), body));
            return piece;
        }
        if self.graph.is_reached_once(to)
            && let Some(piece) = self.pieces.remove(&to)
        {
            return piece;
        }
        let known = self.pieces.get(&to);
        let known = known.expect("what is led to is written before");
        if known.bits <= COPIED_BITS_MAX {
            return known.clone();
        }
        Piece {
            next: Some(self.cell_of(to)),
            ..Piece::default()
        }
    }

    /// A loop that ends by itself, and what comes after it.
    fn write_native(&mut self, first: BlockId, native: Native) -> Piece {
        let end = match native {
            Native::Repeat { .. } => first,
            Native::Until { end } | Native::While { end } => end,
        };
        let placed = self.placed;
        let leave = placed.get(&end).map(|placed| &placed.leave);
        let Some(Leave::Fork { yes, no }) = leave else {
            unreachable!("the end of such a loop has two ways");
        };
        let is_inside = |way: &Edge| {
            let body = self.graph.loops.get(&first);
            body.is_some_and(|body| body.contains(&way.to))
        };
        let (stay, leave) = if is_inside(yes) { (yes, no) } else { (no, yes) };
        let mut piece = self.write_way(end, leave);
        let (op, codes) = match native {
            Native::Repeat { .. } => (control::REPEAT, vec![self.write_way(end, stay)]),
            Native::Until { .. } => (control::UNTIL, vec![self.take(first)]),
            Native::While { .. } => {
                let turn = self.write_way(end, stay);
                (control::WHILE, vec![turn, self.take(first)])
            }
        };
        self.put(&mut piece, bare(op));
        for code in codes {
            let body = self.bodies.add(code.into_body());
            self.put(&mut piece, with_code(self.form_of(body), body));
        }
        if matches!(native, Native::Repeat { .. })
            && let Some(own) = placed.get(&first)
        {
            self.put_all(&mut piece, &own.steps);
        }
        piece
    }

    /// The code from a block on, which nothing else leads to.
    fn take(&mut self, id: BlockId) -> Piece {
        let piece = self.pieces.remove(&id);
        piece.expect("what is led to is written before")
    }

    /// Makes the number on top tell the opposite. If a comparison has just given
    /// it, the opposite one takes its place.
    fn put_opposite<'s>(&self, piece: &mut Piece, steps: &'s [Step]) -> &'s [Step] {
        if let Some((Step::Command(last), before)) = steps.split_last()
            && let Some(other) = opposite(last)
        {
            self.put(piece, other);
            return before;
        }
        self.put(piece, equals_zero());
        steps
    }

    /// What `c0` holds on the way between two blocks, after the loops that are
    /// left have put it back.
    fn return_on_way(&self, from: BlockId, to: BlockId) -> Option<BlockId> {
        let mut here = match self.meetings.get(&from) {
            Some(meeting) => Some(*meeting),
            None => self.returns.get(&from).copied(),
        };
        while let Some(first) = here
            && let Some(body) = self.graph.loops.get(&first)
            && !body.contains(&to)
        {
            here = self.outside(first);
        }
        here
    }

    /// The body of a block that is run from several places or by its name.
    fn cell_of(&mut self, id: BlockId) -> BodyId {
        if let Some(body) = self.cells.get(&id) {
            return *body;
        }
        let piece = self.pieces.get(&id).cloned();
        let piece = piece.expect("what is led to is written before");
        let body = self.bodies.add(piece.into_body());
        self.cells.insert(id, body);
        body
    }

    /// Short code is carried in the instruction, and long code lies in a cell.
    fn form_of(&self, body: BodyId) -> Op {
        let bits = self.bodies.bits.get(body.0).copied().unwrap_or(0);
        if bits <= CELL_BITS {
            cell::PUSHCONT_SHORT
        } else {
            cell::PUSHREFCONT
        }
    }

    /// Puts a command before the code that is there.
    fn put(&self, piece: &mut Piece, command: Command) {
        let bits = self.bodies.bits_of(&command);
        piece.bits += bits;
        piece.cell_bits += bits;
        if piece.cell_bits > CELL_BITS {
            piece.cell_bits = bits;
        }
        piece.steps.push(command);
    }

    fn write_fork(&mut self, id: BlockId, yes: &Edge, no: &Edge) -> Piece {
        let mut write_arm = |way: &Edge| Piece {
            is_rare: self.graph.rare.contains_key(&way.to),
            ..self.write_way(id, way)
        };
        let (yes, no) = (write_arm(yes), write_arm(no));
        if let Some(meeting) = self.meetings.get(&id).copied() {
            let mut piece = self.pieces.remove(&meeting).unwrap_or_default();
            self.put_arms(&mut piece, yes, no);
            return piece;
        }
        // One arm is run by a jump, and the code goes on with the other.
        let is_no_first = no.is_rare || !yes.is_rare && no.bits < yes.bits;
        let (arm, mut rest, forms) = if is_no_first {
            let forms = [control::IFNOTRET, control::IFNOTJMP, control::IFNOTJMPREF];
            (no, yes, forms)
        } else {
            let forms = [control::IFRET, control::IFJMP, control::IFJMPREF];
            (yes, no, forms)
        };
        rest.is_rare = false;
        self.put_arm(&mut rest, arm, &forms);
        rest
    }

    /// Calls one arm or the other. Both come back.
    fn put_arms(&mut self, piece: &mut Piece, yes: Piece, no: Piece) {
        if no.is_empty() {
            self.put_arm(piece, yes, &[control::IF, control::IF, control::IFREF]);
            return;
        }
        if yes.is_empty() {
            self.put_arm(
                piece,
                no,
                &[control::IFNOT, control::IFNOT, control::IFNOTREF],
            );
            return;
        }
        let no_is_short = no.bits <= room_for(&no, piece.cell_bits);
        let carried = if no_is_short { no.bits } else { 0 };
        let yes_is_short = yes.bits <= room_for(&yes, piece.cell_bits + carried);
        let yes = self.bodies.add(yes.into_body());
        let no = self.bodies.add(no.into_body());
        let carry = |body| with_code(cell::PUSHCONT_SHORT, body);
        // From the last command to the first.
        let commands = match (yes_is_short, no_is_short) {
            (true, true) => vec![bare(control::IFELSE), carry(no), carry(yes)],
            (false, true) => vec![with_code(control::IFREFELSE, yes), carry(no)],
            (true, false) => vec![with_code(control::IFELSEREF, no), carry(yes)],
            (false, false) => vec![Command {
                op: control::IFREFELSEREF,
                operands: vec![Operand::Code(yes), Operand::Code(no)],
            }],
        };
        for command in commands {
            self.put(piece, command);
        }
    }

    /// Runs one arm. The forms are for no code, for code that is carried, and
    /// for code in a cell.
    fn put_arm(&mut self, piece: &mut Piece, arm: Piece, forms: &[Op; 3]) {
        let [empty, carried, referred] = *forms;
        if arm.is_empty() && empty != carried {
            self.put(piece, bare(empty));
            return;
        }
        let is_short = arm.bits <= room_for(&arm, piece.cell_bits);
        let body = self.bodies.add(arm.into_body());
        if is_short {
            self.put(piece, bare(carried));
            self.put(piece, with_code(cell::PUSHCONT_SHORT, body));
        } else {
            self.put(piece, with_code(referred, body));
        }
    }
}

/// Writes the code of a function.
pub(crate) fn shape(
    graph: &Graph,
    natives: &Natives,
    placed: &BTreeMap<BlockId, &Placed>,
    bodies: &mut Bodies,
) -> Body {
    let mut shaper = Shaper {
        graph,
        natives,
        placed,
        bodies,
        meetings: BTreeMap::new(),
        returns: BTreeMap::new(),
        pieces: BTreeMap::new(),
        cells: BTreeMap::new(),
    };
    shaper.find_returns();
    for id in graph.order.iter().rev() {
        let piece = shaper.write_block(*id);
        shaper.pieces.insert(*id, piece);
    }
    let first = shaper.pieces.remove(&BlockId(0)).unwrap_or_default();
    first.into_body()
}

/// How long an arm of a fork may be to stand right there, in a cell that holds so
/// much already. A short one always may: then the cell ends a little earlier, and a
/// cell of its own would cost the arm more than all its code. A long one that is
/// rarely run never may: to go past a reference costs less than past its code.
fn room_for(arm: &Piece, cell_bits: usize) -> usize {
    if arm.is_rare {
        return COPIED_BITS_MAX;
    }
    CELL_BITS.saturating_sub(cell_bits).max(COPIED_BITS_MAX)
}

/// Whether the machine does what is meant if the number on top is not zero:
/// `UNTIL` ends then, and `WHILE` goes on. `REPEAT` takes no such number.
fn is_right_way(graph: &Graph, first: BlockId, native: Native, yes: &Edge) -> bool {
    let body = graph.loops.get(&first);
    let stays = body.is_some_and(|body| body.contains(&yes.to));
    match native {
        Native::Repeat { .. } => true,
        Native::Until { .. } => !stays,
        Native::While { .. } => stays,
    }
}

/// The comparison that gives zero where this one does not.
fn opposite(command: &Command) -> Option<Command> {
    const PAIRS: [(Op, Op); 4] = [
        (arithmetic::EQUAL, arithmetic::NEQ),
        (arithmetic::EQINT, arithmetic::NEQINT),
        (arithmetic::LESS, arithmetic::GEQ),
        (arithmetic::GREATER, arithmetic::LEQ),
    ];
    let other = PAIRS.iter().find_map(|(one, other)| {
        if command.op == *one {
            Some(*other)
        } else {
            (command.op == *other).then_some(*one)
        }
    })?;
    let operands = command.operands.clone();
    Some(Command {
        op: other,
        operands,
    })
}

fn equals_zero() -> Command {
    Command {
        op: arithmetic::EQINT,
        operands: vec![Operand::Number(0.into())],
    }
}

fn bare(op: Op) -> Command {
    let operands = vec![];
    Command { op, operands }
}

fn with_code(op: Op, body: BodyId) -> Command {
    Command {
        op,
        operands: vec![Operand::Code(body)],
    }
}
