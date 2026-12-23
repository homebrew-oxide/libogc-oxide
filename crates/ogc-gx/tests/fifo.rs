// SPDX-License-Identifier: Zlib
//! Runs the FIFO code against plain memory instead of registers. The expected values come from
//! libogc unless noted.

use std::cell::Cell;
use std::collections::BTreeMap;

use ogc_gx::*;

#[derive(Default)]
struct Regs {
    cp: BTreeMap<usize, u16>,
    pe: BTreeMap<usize, u16>,
    pi: BTreeMap<usize, u32>,
    efb: BTreeMap<u32, u32>,
    /// Remaining reads for which the memory counter goes on.
    requests: Cell<u16>,
    log: Vec<String>,
}

impl PixelRegs for Regs {
    fn pe(&self, reg: PeReg) -> u16 {
        self.pe.get(&reg.offset()).copied().unwrap_or(0)
    }
    fn set_pe(&mut self, reg: PeReg, value: u16) {
        self.pe.insert(reg.offset(), value);
    }
    fn efb(&self, offset: u32) -> u32 {
        self.efb[&offset]
    }
    fn set_efb(&mut self, offset: u32, value: u32) {
        self.efb.insert(offset, value);
    }
}

impl GpRegs for Regs {
    fn cp(&self, reg: CpReg) -> u16 {
        self.cp.get(&reg.offset()).copied().unwrap_or(0)
    }
    fn set_cp(&mut self, reg: CpReg, value: u16) {
        self.cp.insert(reg.offset(), value);
    }
    fn pi(&self, reg: PiReg) -> u32 {
        self.pi.get(&reg.offset()).copied().unwrap_or(0)
    }
    fn set_pi(&mut self, reg: PiReg, value: u32) {
        if reg == PiReg::GpReset {
            self.log.push(format!("reset {value}"));
        }
        self.pi.insert(reg.offset(), value);
    }
    fn mi(&self, reg: MiReg) -> u16 {
        match reg {
            MiReg::PixelEngineHi => 0,
            MiReg::PixelEngineLo => {
                self.requests.set(self.requests.get().saturating_sub(1));
                self.requests.get()
            }
        }
    }
    fn sync(&mut self) {}
    fn delay(&mut self, ticks: u32) {
        self.log.push(format!("delay {ticks}"));
    }
    fn reset_write_gather_pipe(&mut self) {
        self.log.push("reset pipe".to_owned());
    }
}

impl Regs {
    /// Lists registers as `index=value`, without the ones that are zero.
    fn dump(&self) -> String {
        let cp = self.cp.iter().map(|(k, &v)| ("cp", k / 2, v.into()));
        let pe = self.pe.iter().map(|(k, &v)| ("pe", k / 2, v.into()));
        let pi = self.pi.iter().map(|(k, &v)| ("pi", k / 4, v));
        let all = cp.chain(pe).chain(pi).filter(|r| r.2 != 0);
        all.map(|(block, i, v)| format!("{block}{i}={v:x}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Default)]
struct Thread {
    name: u8,
    suspended: bool,
}

impl GpThread for Thread {
    fn suspend(&mut self) {
        assert!(!self.suspended);
        self.suspended = true;
    }
    fn resume(&mut self) {
        assert!(self.suspended);
        self.suspended = false;
    }
}

#[derive(Default)]
struct Events(Vec<String>);

impl GpEvents for Events {
    fn draw_done(&mut self) {
        self.0.push("done".to_owned());
    }
    fn draw_sync(&mut self, token: u16) {
        self.0.push(format!("sync {token:x}"));
    }
    fn break_pt(&mut self) {
        self.0.push("break".to_owned());
    }
}

struct Setup {
    regs: Regs,
    fifo: GpFifo<Thread>,
    gx: Gx<Vec<u8>>,
}

fn setup(console: Console) -> Setup {
    let mut regs = Regs::default();
    let memory = FifoObj::new(PhysAddr::new(0x8010_0000), 0x4_0000).unwrap();
    // SAFETY: there is no graphics processor.
    let fifo = unsafe { GpFifo::new(console, &mut regs, &memory, Thread::default()) };
    let mut gx = Gx::new(Vec::new(), console, &RenderMode::NTSC_480_INT_DF);
    gx.take_commands();
    // What libogc sends during initialization.
    regs.set_pi(PiReg::FifoWritePtr, 0x10_04a0);
    Setup { regs, fifo, gx }
}

const INIT_CP: &str = "cp17=10 cp18=fffc cp19=13 cp20=c000 cp21=3 cp23=2 cp27=10 cp29=10";
// libogc has 10 in pe0, because GX_PokeZMode loses the lower bits.
const INIT_PE: &str = "pe0=1f pe1=f038 pe3=700 pe4=5 pe5=f";
const INIT_PI: &str = "pi3=100000 pi4=13fffc";

#[test]
fn init() {
    let Setup { regs, .. } = setup(Console::GameCube);
    assert_eq!(
        regs.dump(),
        format!("cp1=15 cp2=4 {INIT_CP} {INIT_PE} {INIT_PI} pi5=1004a0")
    );
}

fn second_fifo(base: u32) -> FifoObj {
    let mut fifo = FifoObj::new(PhysAddr::new(base), 0x2_0000).unwrap();
    fifo.set_ptrs(PhysAddr::new(base + 0x40), PhysAddr::new(base + 0x100))
        .unwrap();
    fifo
}

#[test]
fn separate_fifos() {
    let Setup {
        mut regs, mut fifo, ..
    } = setup(Console::GameCube);
    let mut memory = second_fifo(0x8018_0000);
    memory.set_limits(0x1_8000, 0x8000);
    // SAFETY: there is no graphics processor.
    unsafe { fifo.set_cpu_fifo(&mut regs, &memory) };
    let pi = "pi3=180000 pi4=19fffc pi5=180100";
    assert_eq!(regs.dump(), format!("cp1=1 cp2=4 {INIT_CP} {INIT_PE} {pi}"));
}

#[test]
fn moving_to_another_fifo() {
    let Setup {
        mut regs, mut fifo, ..
    } = setup(Console::GameCube);
    let memory = second_fifo(0x9018_0000);
    let cp = "cp2=3 cp17=1018 cp18=fffc cp19=1019 cp20=c000 cp21=1 cp23=1 cp24=c0 cp26=100 \
              cp27=1018 cp28=40 cp29=1018";
    // SAFETY: there is no graphics processor.
    unsafe { fifo.set_gp_fifo(&mut regs, &memory) };
    assert_eq!(
        regs.dump(),
        format!("cp1=1 {cp} {INIT_PE} {INIT_PI} pi5=1004a0")
    );
    // SAFETY: as above.
    unsafe { fifo.set_cpu_fifo(&mut regs, &memory) };
    let pi = "pi3=10180000 pi4=1019fffc pi5=10180100";
    assert_eq!(regs.dump(), format!("cp1=15 {cp} {INIT_PE} {pi}"));
    fifo.detach_gp_fifo(&mut regs);
    assert_eq!(regs.dump(), format!("{cp} {INIT_PE} {pi}"));
    assert!(fifo.gp_fifo(&regs).is_none());
}

#[test]
fn redirection() {
    let Setup {
        mut regs,
        mut fifo,
        mut gx,
    } = setup(Console::GameCube);
    // Without a redirection there is nothing to restore.
    fifo.restore_write_gather_pipe(&mut regs, &mut gx);
    assert!(gx.take_commands().is_empty());

    gx.flush();
    gx.take_commands();
    // SAFETY: there is no pipe.
    unsafe {
        fifo.redirect_write_gather_pipe(&mut regs, &mut gx, PhysAddr::new(0x8030_0020));
    }
    assert_eq!(gx.take_commands(), [0; 32]);
    let pi = "pi4=4000000 pi5=300020";
    assert_eq!(regs.dump(), format!("cp1=1 cp2=4 {INIT_CP} {INIT_PE} {pi}"));
    fifo.restore_write_gather_pipe(&mut regs, &mut gx);
    assert_eq!(gx.take_commands(), [0; 32]);
    assert_eq!(
        regs.dump(),
        format!("cp1=15 cp2=3 {INIT_CP} {INIT_PE} {INIT_PI} pi5=1004a0")
    );
    assert_eq!(regs.log, ["reset pipe", "reset pipe"]);
}

#[test]
fn reading_pointers_back() {
    let Setup {
        mut regs,
        mut fifo,
        mut gx,
    } = setup(Console::Wii);
    regs.set_pi(PiReg::FifoWritePtr, 0x2010_0060);
    for (reg, value) in [
        (CpReg::ReadPtrLo, 0xff00),
        (CpReg::ReadPtrHi, 0x13),
        (CpReg::DistanceLo, 0x160),
        (CpReg::DistanceHi, 0),
    ] {
        regs.set_cp(reg, value);
    }
    let cpu = fifo.cpu_fifo(&regs, &mut gx).unwrap();
    assert!(gx.take_commands().ends_with(&[0; 32]));
    let ptrs = (PhysAddr::new(0x13_ff00), PhysAddr::new(0x10_0060));
    assert_eq!(
        (cpu.ptrs(), cpu.count(), cpu.wrapped()),
        (ptrs, 0x160, true)
    );
    let gp = fifo.gp_fifo(&regs).unwrap();
    assert_eq!((gp.ptrs(), gp.count(), gp.wrapped()), (ptrs, 0x160, false));
    assert_eq!((gp.base(), gp.size()), (PhysAddr::new(0x10_0000), 0x4_0000));
}

#[test]
fn fifo_objects() {
    let base = PhysAddr::new(0x20_0000);
    assert_eq!(
        FifoObj::new(PhysAddr::new(0x10), FIFO_MIN_SIZE),
        Err(FifoError::Unaligned)
    );
    assert_eq!(
        FifoObj::new(base, FIFO_MIN_SIZE - 32),
        Err(FifoError::TooSmall)
    );
    let mut fifo = FifoObj::new(base, FIFO_MIN_SIZE).unwrap();
    let at = |offset| PhysAddr::new(base.get() + offset);
    assert_eq!(
        fifo.set_ptrs(at(0), at(0x1_0000)),
        Err(FifoError::OutOfRange)
    );
    assert_eq!(fifo.set_ptrs(at(4), at(0)), Err(FifoError::Unaligned));
    // The distance wraps around the end. libogc stores it in the read pointer by mistake.
    fifo.set_ptrs(at(0xff00), at(0x20)).unwrap();
    assert_eq!((fifo.ptrs(), fifo.count()), ((at(0xff00), at(0x20)), 0x120));
}

#[test]
fn breakpoints() {
    let Setup {
        mut regs, mut fifo, ..
    } = setup(Console::GameCube);
    fifo.enable_break_pt(&mut regs, PhysAddr::new(0x8011_2340));
    let break_pt = "cp30=2340 cp31=11";
    let rest = format!("{INIT_CP} {break_pt} {INIT_PE} {INIT_PI} pi5=1004a0");
    assert_eq!(regs.dump(), format!("cp1=37 cp2=4 {rest}"));

    let mut events = Events::default();
    regs.set_cp(CpReg::Status, 0x10);
    fifo.handle_interrupt(&mut regs, &mut events);
    fifo.handle_interrupt(&mut regs, &mut events);
    assert_eq!(events.0, ["break"]);
    assert_eq!(regs.cp(CpReg::Control), 0x17);
    fifo.disable_break_pt(&mut regs);
    assert_eq!(regs.cp(CpReg::Control), 0x15);
}

#[test]
fn a_full_fifo_stops_the_writer() {
    let Setup {
        mut regs, mut fifo, ..
    } = setup(Console::GameCube);
    let mut events = Events::default();
    regs.set_cp(CpReg::Status, 0x01);
    for _ in 0..2 {
        fifo.handle_interrupt(&mut regs, &mut events);
        assert!(fifo.thread().suspended);
        // Only the low watermark can interrupt now.
        assert_eq!(regs.cp(CpReg::Control), 0x19);
    }
    assert_eq!(fifo.overflow_count(), 1);

    regs.set_cp(CpReg::Status, 0x02);
    for _ in 0..2 {
        fifo.handle_interrupt(&mut regs, &mut events);
        assert!(!fifo.thread().suspended);
        assert_eq!(regs.cp(CpReg::Control), 0x15);
    }
    assert_eq!(fifo.reset_overflow_count(), 1);
    assert_eq!(fifo.overflow_count(), 0);
    assert_eq!(
        fifo.set_thread(Thread {
            name: 1,
            suspended: false
        })
        .name,
        0
    );
    assert_eq!(fifo.thread().name, 1);
}

#[test]
fn abort_on_the_gamecube() {
    let Setup {
        mut regs,
        mut fifo,
        mut gx,
    } = setup(Console::GameCube);
    fifo.enable_break_pt(&mut regs, PhysAddr::new(0x8011_2340));
    fifo.abort_frame(&mut regs, &mut gx);
    assert_eq!(regs.log, ["reset 1", "delay 50", "reset 0", "delay 5"]);
    assert_eq!(regs.cp(CpReg::Control), 0x15);
    assert_eq!(regs.pi(PiReg::FifoWritePtr), 0x10_0000);
    assert_eq!(gx.take_commands(), [0; 32]);
}

#[test]
fn abort_on_the_wii() {
    let Setup {
        mut regs,
        mut fifo,
        mut gx,
    } = setup(Console::Wii);
    gx.set_cull_mode(CullMode::None);
    regs.requests.set(3);
    fifo.abort_frame(&mut regs, &mut gx);
    let waits = regs.log.iter().filter(|l| *l == "delay 8").count();
    assert_eq!(waits, 3);
    assert_eq!(
        regs.log[waits..],
        ["reset 1", "delay 50", "reset 0", "delay 5"]
    );

    let mut expected = vec![0; 32];
    for reg in 0x80..0x88 {
        expected.extend([0x08, reg, 0x80, 0, 0, 0]);
    }
    expected.extend([0x10, 0, 0, 0x10, 0, 0, 0, 0, 0x3f]);
    expected.extend([0x10, 0, 0, 0x10, 0x12, 0, 0, 0, 0x01]);
    expected.extend([0x61, 0x58, 0, 0, 0x0f]);
    expected.extend([0; 32]);
    assert_eq!(gx.take_commands(), expected);

    // The vertex descriptor and all formats go out again.
    gx.flush();
    let stream = gx.take_commands();
    assert_eq!(stream.len(), 2 * 6 + 9 + 8 * 3 * 6 + 32);
    assert_eq!(stream[..6], [0x08, 0x50, 0, 0, 0, 0]);
}

#[test]
fn pixel_engine_interrupts() {
    let mut regs = Regs::default();
    let mut events = Events::default();
    regs.set_pe(PeReg::Interrupt, 3);
    regs.set_pe(PeReg::Token, 0xbeef);
    regs.handle_token_interrupt(&mut events);
    assert_eq!(regs.pe(PeReg::Interrupt), 7);
    regs.set_pe(PeReg::Interrupt, 3);
    regs.handle_finish_interrupt(&mut events);
    assert_eq!(regs.pe(PeReg::Interrupt), 0xb);
    assert_eq!(events.0, ["sync beef", "done"]);
}

#[test]
fn processor_access() {
    let mut regs = Regs::default();
    regs.poke_alpha_mode(Compare::GreaterEqual, 0x55);
    regs.poke_alpha_read(AlphaRead::None);
    regs.poke_dst_alpha(Some(0x66));
    regs.poke_alpha_update(true);
    regs.poke_color_update(true);
    regs.poke_dither(true);
    regs.poke_blend_mode(
        BlendMode::Subtract,
        SrcFactor::SrcAlpha,
        DstFactor::One,
        LogicOp::Or,
    );
    assert_eq!(regs.dump(), "pe1=7c3d pe2=166 pe3=655 pe4=6");
    regs.poke_z_mode(true, Compare::Less, false);
    assert_eq!(regs.pe(PeReg::ZMode), 3);

    let color = Color::new(1, 2, 3, 4);
    regs.poke_argb(639, 527, color);
    assert_eq!(regs.efb, BTreeMap::from([(0x20_f9fc, 0x0401_0203)]));
    assert_eq!(regs.peek_argb(639, 527), color);
    regs.poke_z(1, 2, 0x12_3456);
    assert_eq!(regs.efb[&0x40_2004], 0x12_3456);
    assert_eq!(regs.peek_z(1, 2), 0x12_3456);
}

#[test]
fn status_and_counters() {
    let mut regs = Regs::default();
    for i in 0..8 {
        regs.cp.insert(0x40 + i * 2, 0x10 + i as u16);
        regs.cp.insert(0x50 + i * 2, 0x20 + i as u16);
        regs.pe.insert(0x10 + i * 2, 0x30 + i as u16);
    }
    assert_eq!(
        regs.xf_ras_metric(),
        XfRasCounters {
            ras_busy: 0x11_0010,
            clocks: 0x13_0012,
            xf_wait_in: 0x15_0014,
            xf_wait_out: 0x17_0016,
        }
    );
    assert_eq!(
        regs.vcache_metric(),
        VCacheCounters {
            check: 0x21_0020,
            miss: 0x23_0022,
            stall: 0x25_0024,
        }
    );
    let expected = BoundingBox {
        left: 0x30,
        right: 0x31,
        top: 0x32,
        bottom: 0x33,
    };
    assert_eq!(regs.bounding_box(), expected);

    regs.set_cp(CpReg::Status, 0b01010);
    let expected = GpStatus {
        under_low: true,
        command_idle: true,
        ..GpStatus::default()
    };
    assert_eq!(regs.gp_status(), expected);

    let mut gx = setup(Console::GameCube).gx;
    assert_eq!(gx.gp_metric(&regs), 0);
    gx.set_gp_metric(&mut regs, Perf0::Vertices, Perf1::CallReq);
    assert_eq!(regs.cp(CpReg::PerfSelect), 3);
    assert_eq!(gx.gp_metric(&regs), 0x11_0010);
    gx.set_gp_metric(&mut regs, Perf0::ClipRatio, Perf1::None);
    assert_eq!(regs.cp(CpReg::PerfSelect), 0);
    regs.set_cp32((CpReg::Counter0Lo, CpReg::Counter0Hi), 400);
    regs.set_cp32((CpReg::Counter1Lo, CpReg::Counter1Hi), 100);
    assert_eq!(gx.gp_metric(&regs), 250);
}

#[test]
fn clocks_per_vertex() {
    struct Done(u32);
    impl DrawDoneSignal for Done {
        fn arm(&mut self) {}
        fn wait(&mut self) {
            self.0 += 1;
        }
    }
    let mut regs = Regs::default();
    regs.set_cp(CpReg::ClocksPerVertexOut, 0x1234);
    let mut signal = Done(0);
    let clocks = setup(Console::GameCube)
        .gx
        .read_clks_per_vtx(&mut regs, &mut signal);
    assert_eq!((clocks, signal.0), (0x12, 1));
    assert_eq!(regs.cp(CpReg::ClocksPerVertexX), 0x1007);
}
