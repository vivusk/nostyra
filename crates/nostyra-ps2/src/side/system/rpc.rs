//! Calls between the two computers, on this side: services that modules offer, commands
//! that they send and take, and data for the main processor.

use super::threads::Thread;
use super::{back, back_to, Side};
use crate::side::cpu::{A0, RA, V0};
use crate::side::link::{command, get, packet, Message};
use crate::side::{Due, MEMORY, RATIO};
use std::collections::{BTreeMap, VecDeque};

/// Commands for handlers are kept here until these ran.
const COPIES: u32 = 0x1_C000;
const COPY: u32 = 128;
const COPY_COUNT: u32 = 32;

/// Fields of a service's description in memory.
mod field {
    pub const FUNCTION: u32 = 0x04;
    pub const BUFFER: u32 = 0x08;
    pub const SIZE: u32 = 0x0C;
    pub const CLIENT: u32 = 0x1C;
    pub const NUMBER: u32 = 0x24;
    pub const QUEUE: u32 = 0x40;
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Server {
    /// Where its description is in memory.
    pub at: u32,
    pub service: u32,
    queue: u32,
    /// The calls that wait: what the answer needs, where it goes, and its size.
    waiting: VecDeque<Request>,
}

kept!(Server {
    at,
    service,
    queue,
    waiting
});

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Request {
    who: [u32; 4],
    number: u32,
    size: u32,
    to: u32,
    room: u32,
}

kept!(Request {
    who,
    number,
    size,
    to,
    room
});

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Commands {
    /// By number: a function, what it is told, and its global pointer.
    handlers: BTreeMap<u32, [u32; 3]>,
    pub registers: [u32; 32],
    copies: u32,
    /// The calls that are being worked on, by service.
    current: BTreeMap<u32, Request>,
    /// The order in which services were called.
    order: VecDeque<u32>,
}

kept!(Commands {
    handlers,
    registers,
    copies,
    current,
    order
});

impl Side {
    // ---- sending ----

    pub(crate) fn link_call(&mut self, function: u32, [a, b, c, d]: [u32; 4]) -> u32 {
        match function {
            4..=6 => 0,
            7 => self.send_list(a, b, None),
            32 => self.send_list(a, b, Some((c, d))),
            8 => {
                let ahead = a.wrapping_sub(self.system.arrived) as i32;
                if ahead > 0 {
                    u32::from(ahead > 1)
                } else {
                    u32::MAX
                }
            }
            21 => self.read_link(2),
            22 => {
                self.write_link(2, a);
                0
            }
            23 => self.read_link(3),
            24 => {
                self.write_link(3, a);
                0
            }
            25 => self.read_link(0),
            26 => self.read_link(1),
            27 => {
                self.write_link(1, a);
                0
            }
            29 => 1,
            _ => {
                self.note(|| format!("link function {function}: {a:X} {b:X} {c:X} {d:X}"));
                0
            }
        }
    }

    /// A list of places here, places there, sizes and attributes. Gives the number by which
    /// its end can be asked for.
    fn send_list(&mut self, list: u32, count: u32, after: Option<(u32, u32)>) -> u32 {
        let mut data = Vec::new();
        for i in 0..count.min(32) {
            let [from, to, size] =
                std::array::from_fn(|j| self.read32(list.wrapping_add(i * 16 + j as u32 * 4)));
            data.push((to, self.stretch(from, size.min(MEMORY as u32)).to_vec()));
        }
        let number = self.next_number();
        self.queue_from_here(data, Vec::new(), after);
        number
    }

    fn next_number(&mut self) -> u32 {
        self.system.sent = self.system.sent.wrapping_add(1) & 0x3FFF_FFFF;
        self.system.sent
    }

    fn queue_from_here(
        &mut self,
        data: Vec<(u32, Vec<u8>)>,
        packet: Vec<u8>,
        after: Option<(u32, u32)>,
    ) {
        let bytes: usize = data.iter().map(|(_, part)| part.len()).sum::<usize>() + packet.len();
        // The link moves four bytes a cycle at best.
        let at = (self.now() + 200 + bytes as u64 / 4) * RATIO;
        self.queue_message(Message {
            at,
            data,
            packet,
            number: self.system.sent,
            after: after.map(|(function, argument)| [function, argument]),
            ..Message::default()
        });
        self.look = true;
    }

    /// The function that wanted to know that data has gone is called.
    pub(crate) fn sent(&mut self, function: u32, argument: u32) {
        let gp = self.own_gp();
        self.soon(function, gp, [argument, 0]);
    }

    pub(crate) fn command_call(&mut self, function: u32, [a, b, c, d]: [u32; 4]) -> Option<u32> {
        Some(match function {
            4 | 5 | 8 | 9 | 14 => 0,
            6 => self.system.commands.registers[a as usize & 31],
            7 => {
                self.system.commands.registers[a as usize & 31] = b;
                0
            }
            10 => {
                let gp = self.own_gp();
                self.system.commands.handlers.insert(a, [b, c, gp]);
                0
            }
            11 => {
                self.system.commands.handlers.remove(&a);
                0
            }
            // A number, the packet and its size, then data that goes along.
            12 | 13 | 28 | 29 => {
                let (to, bytes) = (self.argument(4), self.argument(5));
                let mut packet = self.stretch(b, c.clamp(16, 112)).to_vec();
                let bytes = if d == 0 { 0 } else { bytes.min(MEMORY as u32) };
                let head = [packet.len() as u32 | bytes << 8, to, a];
                for (place, word) in packet.as_chunks_mut::<4>().0.iter_mut().zip(head) {
                    *place = word.to_le_bytes();
                }
                let mut data = Vec::new();
                if bytes > 0 {
                    data.push((to, self.stretch(d, bytes).to_vec()));
                }
                let after = (function >= 28).then(|| (self.argument(6), self.argument(7)));
                let number = self.next_number();
                self.queue_from_here(data, packet, after);
                number
            }
            17 => {
                self.register_server([a, b, c, d]);
                0
            }
            19 => {
                self.give_all(a, &[b, 0, 0, 0, 0, 0]);
                0
            }
            20 => self.next_request(a),
            21 => {
                let after = self.cpu.r[RA];
                self.work_on(a, after, 0);
                return None;
            }
            22 => {
                if let Some(thread) = self.own_thread() {
                    thread.request = Some([0, 0, a]);
                }
                self.cpu.pc = back_to(back::REQUEST_LOOP);
                return None;
            }
            // Data out of the main processor's memory.
            23 => {
                let bytes = d.min(MEMORY as u32);
                let own = self.own() as usize;
                let at = (self.now() + 500 + u64::from(bytes) / 4) * RATIO;
                self.queue_message(Message {
                    at,
                    fetch: Some(([b, c, bytes], own)),
                    ..Message::default()
                });
                self.wait_for(super::threads::Wait::Module(0));
                return None;
            }
            24 => {
                self.system.servers.retain(|server| server.at != a);
                a
            }
            25 => {
                self.system.servers.retain(|server| server.queue != a);
                a
            }
            _ => {
                self.note(|| format!("command function {function}: {a:X} {b:X} {c:X} {d:X}"));
                0
            }
        })
    }

    fn own_thread(&mut self) -> Option<&mut Thread> {
        let own = self.system.running?;
        self.system.threads.get_mut(own)?.as_mut()
    }

    // ---- services ----

    fn register_server(&mut self, [at, service, function, buffer]: [u32; 4]) {
        let (other, other_buffer, queue) = (self.argument(4), self.argument(5), self.argument(6));
        let words = [service, function, buffer, 0, other, other_buffer];
        self.give_all(at, &[0; 17]);
        self.give_all(at, &words);
        self.write32(at.wrapping_add(field::QUEUE), queue);
        self.system.servers.retain(|server| server.at != at);
        self.system.servers.push(Server {
            at,
            service,
            queue,
            waiting: VecDeque::new(),
        });
    }

    /// The description of a service that a module offers, and its buffer.
    pub(crate) fn server(&mut self, service: u32) -> Option<[u32; 2]> {
        let mut servers = self.system.servers.iter().rev();
        let at = servers.find(|server| server.service == service)?.at;
        Some([at, self.read32(at.wrapping_add(field::BUFFER))])
    }

    /// The main program calls a service whose description lies at `at`. False if there is
    /// none.
    pub(crate) fn server_called(&mut self, at: u32, call: &[u8]) -> bool {
        let servers = &mut self.system.servers;
        let Some(server) = servers.iter_mut().find(|server| server.at == at) else {
            return false;
        };
        server.waiting.push_back(Request {
            who: std::array::from_fn(|i| get(call, 16 + i * 4)),
            number: get(call, 32),
            size: get(call, 36),
            to: get(call, 40),
            room: get(call, 44).min(MEMORY as u32),
        });
        let queue = server.queue;
        self.system.commands.order.push_back(at);
        self.write32(queue.wrapping_add(12), at);
        let thread = self.read32(queue);
        self.wake(thread);
        true
    }

    /// The next service of a queue that was called.
    fn next_request(&mut self, queue: u32) -> u32 {
        let servers = &self.system.servers;
        let order = &mut self.system.commands.order;
        let mine = |at: &u32| {
            let server = servers.iter().find(|server| server.at == *at);
            server.is_some_and(|server| server.queue == queue)
        };
        let next = order.iter().position(mine).and_then(|i| order.remove(i));
        self.write32(queue.wrapping_add(4), u32::from(next.is_some()));
        let Some(at) = next else {
            self.write32(queue.wrapping_add(12), 0);
            return 0;
        };
        let servers = &mut self.system.servers;
        let server = servers.iter_mut().find(|server| server.at == at);
        if let Some(request) = server.and_then(|server| server.waiting.pop_front()) {
            self.system.commands.current.insert(at, request);
            self.write32(at + field::SIZE, request.size);
            self.write32(at + field::CLIENT, request.who[3]);
            self.write32(at + field::NUMBER, request.number);
        }
        at
    }

    /// Calls the function of a service; `after` is where the thread goes on then, unless it
    /// does nothing but serve `queue`.
    fn work_on(&mut self, at: u32, after: u32, queue: u32) {
        let word = |side: &mut Self, field| side.read32(at.wrapping_add(field));
        let (function, buffer) = (word(self, field::FUNCTION), word(self, field::BUFFER));
        let (number, size) = (word(self, field::NUMBER), word(self, field::SIZE));
        if let Some(thread) = self.own_thread() {
            thread.request = Some([at, after, queue]);
        }
        self.cpu.pc = function;
        self.cpu.r[A0..A0 + 3].copy_from_slice(&[number, buffer, size]);
        self.cpu.r[RA] = back_to(back::REQUEST);
    }

    /// The function of a service is done: its result goes back.
    pub(crate) fn request_done(&mut self) {
        let result = self.cpu.r[V0];
        let Some([at, after, queue]) = self.own_thread().and_then(|t| t.request) else {
            return;
        };
        if let Some(request) = self.system.commands.current.remove(&at) {
            let mut data = Vec::new();
            if request.room > 0 && request.to != 0 && result != 0 {
                data.push((request.to, self.stretch(result, request.room).to_vec()));
            }
            let [a, b, c, d] = request.who;
            let words = [a, b, c, d, command::CALL, 0, 0, 0];
            self.next_number();
            self.queue_from_here(data, packet(command::RPC_END, 0, &words), None);
        }
        self.cpu.pc = if queue != 0 {
            back_to(back::REQUEST_LOOP)
        } else {
            after
        };
    }

    /// A thread that does nothing but serve.
    pub(crate) fn request_loop(&mut self) {
        let Some([_, _, queue]) = self.own_thread().and_then(|t| t.request) else {
            return;
        };
        let next = self.next_request(queue);
        if next != 0 {
            return self.work_on(next, 0, queue);
        }
        // Whoever calls wakes it; then it comes here again.
        self.sleep();
    }

    /// A command from the main program for a module's handler. False if there is none.
    pub(crate) fn command_arrived(&mut self, number: u32, data: &[u8]) -> bool {
        let handler = self.system.commands.handlers.get(&number).copied();
        let Some([function, argument, gp]) = handler else {
            return false;
        };
        let commands = &mut self.system.commands;
        let place = COPIES + commands.copies * COPY;
        commands.copies = (commands.copies + 1) % COPY_COUNT;
        self.put(place, &data[..data.len().min(COPY as usize)]);
        self.soon(function, gp, [place, argument]);
        true
    }

    pub(crate) fn message_gone(&mut self, message: &Message) {
        self.system.arrived = self.system.arrived.max(message.number);
        if let Some([function, argument]) = message.after {
            self.plan(1, Due::Sent(function, argument));
        }
    }

    pub(crate) fn fetched(&mut self, thread: usize) {
        self.go_on(thread, 0);
    }

    pub(crate) fn command_register(&mut self, number: u32, value: u32) {
        self.system.commands.registers[number as usize & 31] = value;
    }
}
