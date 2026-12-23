// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Program for the signal processor.
//!
//! Each line has the words of one instruction and its source. The program copies
//! the parameters of a voice, mixes 96 samples of it into its own memory and
//! copies the parameters back. The mails that it takes are in
//! [`Mail`](crate::mixer::Mail).

/// Address of the first instruction. The words before are the exception table.
pub const START: u16 = 0x10;

#[rustfmt::skip]
pub const PROGRAM: [u16; 500] = [
    // DMACR: equ 0xffc9
    // DMABLEN: equ 0xffcb
    // DMADSPM: equ 0xffcd
    // DMAMMEMH: equ 0xffce
    // DMAMMEML: equ 0xffcf
    // ACCOEF: equ 0xffa0
    // ACFMT: equ 0xffd1
    // ACSAH: equ 0xffd4
    // ACSAL: equ 0xffd5
    // ACEAH: equ 0xffd6
    // ACEAL: equ 0xffd7
    // ACCAH: equ 0xffd8
    // ACCAL: equ 0xffd9
    // ACPDS: equ 0xffda
    // ACYN1: equ 0xffdb
    // ACYN2: equ 0xffdc
    // ACDAT: equ 0xffdd
    // ACGAN: equ 0xffde
    // DIRQ: equ 0xfffb
    // DMBH: equ 0xfffc
    // DMBL: equ 0xfffd
    // CMBH: equ 0xfffe
    // CMBL: equ 0xffff
    // DMADMEM: equ 0x0
    // DMAIMEM: equ 0x2
    // DMA_TO_DSP: equ 0x0
    // DMA_TO_CPU: equ 0x1
    // MEM_REG: equ 0x0
    // PB_MADDRH: equ MEM_REG
    // PB_MADDRL: equ MEM_REG+0x01
    // PB_ADDR: equ MEM_REG+0x200
    // OUTBUF_ADDRH: equ PB_ADDR
    // OUTBUF_ADDRL: equ PB_ADDR+0x01
    // SNDBUF_SADDRH: equ PB_ADDR+0x02
    // SNDBUF_SADDRL: equ PB_ADDR+0x03
    // SNDBUF_EADDRH: equ PB_ADDR+0x04
    // SNDBUF_EADDRL: equ PB_ADDR+0x05
    // SNDBUF_CADDRH: equ PB_ADDR+0x06
    // SNDBUF_CADDRL: equ PB_ADDR+0x07
    // YN1: equ PB_ADDR+0x08
    // YN2: equ PB_ADDR+0x09
    // PDS: equ PB_ADDR+0x0a
    // FREQ_SMPH: equ PB_ADDR+0x0b
    // FREQ_SMPL: equ PB_ADDR+0x0c
    // SMP_CNT: equ PB_ADDR+0x0d
    // SMP_L: equ PB_ADDR+0x0e
    // SMP_R: equ PB_ADDR+0x0f
    // VOLUME_L: equ PB_ADDR+0x10
    // VOLUME_R: equ PB_ADDR+0x11
    // DELAY_SMPH: equ PB_ADDR+0x12
    // DELAY_SMPL: equ PB_ADDR+0x13
    // FLAGS_SMPH: equ PB_ADDR+0x14
    // FLAGS_SMPL: equ PB_ADDR+0x15
    // LOOP_PDS: equ PB_ADDR+0x16
    // LOOP_YN1: equ PB_ADDR+0x17
    // LOOP_YN2: equ PB_ADDR+0x18
    // MEM_SMP_BUF: equ 0x0800
    // MEM_TMP_BUF: equ 0x0a00
    // MEM_SND_BUF: equ 0x0c00
    // PB_STURCT_SIZE: equ 64
    // NUM_SAMPLES: equ 96
    // DEF_FREQ_INT: equ 0x0001
    // VOICE_FLAGL_PAUSE: equ 0x0008
    // VOICE_FLAGL_LOOP: equ 0x0010
    // VOICE_FLAGL_ONCE: equ 0x0020
    // VOICE_FLAGH_END: equ 0x0010
    // VOICE_FLAGH_STOP: equ 0x0020
    // VOICE_FLAGH_RUN: equ 0x4000
    // ACCL_FMT_8BIT: equ 0x0019
    // ACCL_FMT_16BIT: equ 0x000a
    // ACCL_GAIN_8BIT: equ 0x0100
    // ACCL_GAIN_16BIT: equ 0x0800
    // _start:
    0x0000,          // nop
    0x0000,          // nop
    0x029f, 0x01d8,  // jmp exception1
    0x029f, 0x01d9,  // jmp exception2
    0x029f, 0x01da,  // jmp exception3
    0x029f, 0x01db,  // jmp exception4
    0x029f, 0x01dc,  // jmp exception5
    0x029f, 0x01e6,  // jmp exception6
    0x029f, 0x01e7,  // jmp exception7
    0x1302,          // sbset #0x02
    0x1303,          // sbset #0x03
    0x1204,          // sbclr #0x04
    0x1305,          // sbset #0x05
    0x1306,          // sbset #0x06
    0x8e00,          // s16
    0x8c00,          // clr15
    0x8b00,          // m0
    0x0092, 0x00ff,  // lri $config, #0xff
    0x0088, 0xffff,  // lri $wr0, #0xffff
    0x0089, 0xffff,  // lri $wr1, #0xffff
    0x008a, 0xffff,  // lri $wr2, #0xffff
    0x008b, 0xffff,  // lri $wr3, #0xffff
    // main:
    0x16fc, 0xdcd1,  // si @DMBH, #0xdcd1
    0x16fd, 0x0000,  // si @DMBL, #0x0000
    0x16fb, 0x0001,  // si @DIRQ, #0x01
    // recv_cmd:
    0x8100,          // clr $acc0
    0x8900,          // clr $acc1
    0x02bf, 0x01c0,  // call wait_mail_sent
    0x02bf, 0x01c6,  // call wait_mail_recv
    0x009e, 0xcdd1,  // lri $acc0.m, #0xcdd1
    0x8200,          // cmp
    0x0295, 0x0050,  // jeq sys_commands
    0x009e, 0xface,  // lri $acc0.m, #0xface
    0x8200,          // cmp
    0x0294, 0x004e,  // jne wait_commands
    0x27ff,          // lrs $acc1.m, @CMBL
    0x0380, 0x0010,  // cmpi $acc1.m, #0x0010
    0x0295, 0x00be,  // jeq process_first_voice
    0x0380, 0x0020,  // cmpi $acc1.m, #0x0020
    0x0295, 0x00b8,  // jeq process_next_voice
    0x0380, 0x0080,  // cmpi $acc1.m, #0x0080
    0x0295, 0x00ae,  // jeq get_pb_address
    0x0380, 0x0100,  // cmpi $acc1.m, #0x0100
    0x0295, 0x009b,  // jeq send_samples
    0x009e, 0xdead,  // lri $acc0.m, #0xdead
    0x8200,          // cmp
    0x0295, 0x0093,  // jeq task_terminate
    // wait_commands:
    0x029f, 0x0028,  // jmp recv_cmd
    // sys_commands:
    0x27ff,          // lrs $acc1.m, @CMBL
    0x0380, 0x0001,  // cmpi $acc1.m, #0x0001
    0x0295, 0x005a,  // jeq run_nexttask
    0x0380, 0x0002,  // cmpi $acc1.m, #0x0002
    0x0295, 0x8000,  // jeq 0x8000
    0x0021,          // halt
    // run_nexttask:
    0x8e00,          // s16
    0x8100,          // clr $acc0
    0x8900,          // clr $acc1
    0x02bf, 0x01cc,  // call wait_mail_acc0
    0x24ff,          // lrs $acc0.l, @CMBL
    0x02bf, 0x01d2,  // call wait_mail_acc1
    0x25ff,          // lrs $acc1.l, @CMBL
    0x02bf, 0x01d2,  // call wait_mail_acc1
    0x27ff,          // lrs $acc1.m, @CMBL
    0x2ece,          // srs @DMAMMEMH, $acc0.m
    0x2ccf,          // srs @DMAMMEML, $acc0.l
    0x16c9, 0x0001,  // si @DMACR, #DMA_TO_CPU
    0x2fcd,          // srs @DMADSPM, $acc1.m
    0x2dcb,          // srs @DMABLEN, $acc1.l
    0x8100,          // clr $acc0
    0x8900,          // clr $acc1
    0x02bf, 0x01cc,  // call wait_mail_acc0
    0x24ff,          // lrs $acc0.l, @CMBL
    0x1c9e,          // mrr $ix0, $acc0.m
    0x1cbc,          // mrr $ix1, $acc0.l
    0x02bf, 0x01d2,  // call wait_mail_acc1
    0x25ff,          // lrs $acc1.l, @CMBL
    0x02bf, 0x01d2,  // call wait_mail_acc1
    0x27ff,          // lrs $acc1.m, @CMBL
    0x1cdf,          // mrr $ix2, $acc1.m
    0x1cfd,          // mrr $ix3, $acc1.l
    0x8100,          // clr $acc0
    0x02bf, 0x01cc,  // call wait_mail_acc0
    0x26ff,          // lrs $acc0.m, @CMBL
    0x1c1e,          // mrr $ar0, $acc0.m
    0x8900,          // clr $acc1
    0x02bf, 0x01d2,  // call wait_mail_acc1
    0x20ff,          // lrs $acx0.l, @CMBL
    0x1f5f,          // mrr $acx0.h, $acc1.m
    0x02bf, 0x01cc,  // call wait_mail_acc0
    0x21ff,          // lrs $acx1.l, @CMBL
    0x02bf, 0x01cc,  // call wait_mail_acc0
    0x23ff,          // lrs $acx1.h, @CMBL
    // wait_dmem_dma:
    0x26c9,          // lrs $acc0.m, @DMACR
    0x02a0, 0x0004,  // andf $acc0.m, #0x0004
    0x029c, 0x008b,  // jlnz wait_dmem_dma
    0x029f, 0x80b5,  // jmp 0x80b5
    0x0021,          // halt
    // task_terminate:
    0x16fc, 0xdcd1,  // si @DMBH, #0xdcd1
    0x16fd, 0x0003,  // si @DMBL, #0x0003
    0x16fb, 0x0001,  // si @DIRQ, #0x01
    0x029f, 0x0028,  // jmp recv_cmd
    // send_samples:
    0x0080, 0x0c00,  // lri $ar0, #MEM_SND_BUF
    0x0901,          // lris $acx1.l, #DMA_TO_CPU
    0x0098, 0x0180,  // lri $acx0.l, #NUM_SAMPLES*4
    0x00de, 0x0200,  // lr $acc0.m, @OUTBUF_ADDRH
    0x00dc, 0x0201,  // lr $acc0.l, @OUTBUF_ADDRL
    0x02bf, 0x017d,  // call dma_data
    0x16fc, 0xdcd1,  // si @DMBH, #0xdcd1
    0x16fd, 0x0004,  // si @DMBL, #0x0004
    0x16fb, 0x0001,  // si @DIRQ, #0x01
    0x029f, 0x0028,  // jmp recv_cmd
    // get_pb_address:
    0x02bf, 0x01c6,  // call wait_mail_recv
    0x0082, 0x0000,  // lri $ar2, #PB_MADDRH
    0x26fe,          // lrs $acc0.m, @CMBH
    0x1b5e,          // srri @$ar2, $acc0.m
    0x26ff,          // lrs $acc0.m, @CMBL
    0x1a5e,          // srr @$ar2, $acc0.m
    0x029f, 0x0028,  // jmp recv_cmd
    // process_next_voice:
    0x16c9, 0x0000,  // si @DMACR, #DMA_TO_DSP
    0x02bf, 0x016d,  // call dma_pb_block
    0x029f, 0x00ca,  // jmp dsp_mixer
    // process_first_voice:
    0x16c9, 0x0000,  // si @DMACR, #DMA_TO_DSP
    0x02bf, 0x016d,  // call dma_pb_block
    0x0080, 0x0c00,  // lri $ar0, #MEM_SND_BUF
    0x009d, 0x0000,  // lri $acc1.l, #0
    0x0098, 0x00c0,  // lri $acx0.l, #NUM_SAMPLES*2
    0x0058,          // loop $acx0.l
    0x1b1d,          // srri @$ar0, $acc1.l
    // dsp_mixer:
    0x8100,          // clr $acc0
    0x00df, 0x0215,  // lr $acc1.m, @FLAGS_SMPL
    0x03c0, 0x0008,  // andcf $acc1.m, #VOICE_FLAGL_PAUSE
    0x029d, 0x015b,  // jlz finish_voice
    0x00df, 0x0214,  // lr $acc1.m, @FLAGS_SMPH
    0x03c0, 0x4000,  // andcf $acc1.m, #VOICE_FLAGH_RUN
    0x029c, 0x015b,  // jlnz finish_voice
    0x0081, 0x0202,  // lri $ar1, #SNDBUF_SADDRH
    0x193e,          // lrri $acc0.m, @$ar1
    0x18bc,          // lrrd $acc0.l, @$ar1
    0xb100,          // tst $acc0
    0x0295, 0x015b,  // jeq finish_voice
    // no_change_buffer:
    0x00dd, 0x0215,  // lr $acc1.l, @FLAGS_SMPL
    0x1ffd,          // mrr $acc1.m, $acc1.l
    0x0340, 0x0002,  // andi $acc1.m, #0x02
    0x0300, 0x01f0,  // addi $acc1.m, #select_format
    0x1c7f,          // mrr $ar3, $acc1.m
    0x021b,          // ilrri $acc0.m, @$ar3
    0x031b,          // ilrri $acc1.m, @$ar3
    0x02bf, 0x018b,  // call setup_accl
    0x1ffd,          // mrr $acc1.m, $acc1.l
    0x0340, 0x0007,  // andi $acc1.m, #0x07
    0x0300, 0x01e8,  // addi $acc1.m, #select_mixer
    0x1c7f,          // mrr $ar3, $acc1.m
    0x0313,          // ilrr $acc1.m, @$ar3
    0x1c7f,          // mrr $ar3, $acc1.m
    0x0081, 0x020e,  // lri $ar1, #SMP_L
    0x8151,          // clr'l $acc0 : $acx0.h, @$ar1
    0x193b,          // lrri $acx1.h, @$ar1
    0x1926,          // lrri $ix2, @$ar1
    0x1927,          // lrri $ix3, @$ar1
    0x1930,          // lrri $acc0.h, @$ar1
    0x193e,          // lrri $acc0.m, @$ar1
    0x0080, 0x0c00,  // lri $ar0, #MEM_SND_BUF
    0x0098, 0x0060,  // lri $acx0.l, #NUM_SAMPLES
    0x0081, 0x020b,  // lri $ar1, #FREQ_SMPH
    0x0089, 0x0004,  // lri $wr1, #0x0004
    0xb100,          // tst $acc0
    0x0295, 0x0112,  // jeq no_delay
    0x0084, 0x0002,  // lri $ix0, #2
    0x0078, 0x010c,  // bloop $acx0.l, delay_loop
    0x7800,          // decm $acc0.m
    0x0295, 0x010d,  // jeq exit_delay
    // delay_loop:
    0x0010,          // addarn $ar0, $ix0
    // exit_delay:
    0x1f0f,          // mrr $acx0.l, $st3
    0x00f0, 0x0212,  // sr @DELAY_SMPH, $acc0.h
    0x00fe, 0x0213,  // sr @DELAY_SMPL, $acc0.m
    // no_delay:
    0x8f00,          // s40
    0x0078, 0x014b,  // bloop $acx0.l, dspmixer_loop_end
    0x191f,          // lrri $acc1.m, @$ar0
    0x181e,          // lrr $acc0.m, @$ar0
    0x4704,          // addr'dr $acc1.m, $acx1.h : $ar0
    0x4438,          // addr's $acc0.m, $acx0.h : @$ar0, $acc1.m
    0x1b1e,          // srri @$ar0, $acc0.m
    0x8159,          // clr'l $acc0 : $acx1.h, @$ar1
    0x1939,          // lrri $acx1.l, @$ar1
    0x183c,          // lrr $acc0.l, @$ar1
    0x4a00,          // addax $acc0, $acx1
    0x1f1e,          // mrr $acx0.l, $acc0.m
    0x1b3c,          // srri @$ar1, $acc0.l
    0x0601,          // cmpis $acc0.m, #DEF_FREQ_INT
    0x1760,          // jrge $ar3
    0x029f, 0x014a,  // jmp no_mix
    // mono_unsigned_mix:
    0x0078, 0x0127,  // bloop $acx0.l, mono_unsigned_mix_end
    0x26dd,          // lrs $acc0.m, @ACDAT
    // mono_unsigned_mix_end:
    0x1ffe,          // mrr $acc1.m, $acc0.m
    0x0220, 0x8000,  // xori $acc0.m, #0x8000
    0x0320, 0x8000,  // xori $acc1.m, #0x8000
    0x029f, 0x0142,  // jmp mix_samples
    // mono_mix:
    0x0078, 0x0131,  // bloop $acx0.l, mono_mix_end
    0x26dd,          // lrs $acc0.m, @ACDAT
    // mono_mix_end:
    0x1ffe,          // mrr $acc1.m, $acc0.m
    0x029f, 0x0142,  // jmp mix_samples
    // stereo_unsigned_mix:
    0x0078, 0x0137,  // bloop $acx0.l, stereo_unsigned_mix_end
    0x26dd,          // lrs $acc0.m, @ACDAT
    // stereo_unsigned_mix_end:
    0x27dd,          // lrs $acc1.m, @ACDAT
    0x0220, 0x8000,  // xori $acc0.m, #0x8000
    0x0320, 0x8000,  // xori $acc1.m, #0x8000
    0x029f, 0x0142,  // jmp mix_samples
    // stereo_mix:
    0x0078, 0x0141,  // bloop $acx0.l, stereo_mix_end
    0x26dd,          // lrs $acc0.m, @ACDAT
    // stereo_mix_end:
    0x27dd,          // lrs $acc1.m, @ACDAT
    // mix_samples:
    0x1f46,          // mrr $acx0.h, $ix2
    0xc000,          // mulc $acc0.m, $acx0.h
    0x1f67,          // mrr $acx1.h, $ix3
    0xde00,          // mulcmv $acc1.m, $acx1.h, $acc0
    0x1488,          // asl $acc0, #8
    0x6f31,          // movp's $acc1 : @$ar1, $acc0.m
    0x1588,          // asl $acc1, #8
    0x1abf,          // srrd @$ar1, $acc1.m
    // no_mix:
    0x193a,          // lrri $acx0.h, @$ar1
    // dspmixer_loop_end:
    0x193b,          // lrri $acx1.h, @$ar1
    // mixer_end:
    0x8e00,          // s16
    0x0089, 0xffff,  // lri $wr1, #0xffff
    0x0081, 0x020a,  // lri $ar1, #PDS
    0x26da,          // lrs $acc0.m, @ACPDS
    0x1abe,          // srrd @$ar1, $acc0.m
    0x26dc,          // lrs $acc0.m, @ACYN2
    0x1abe,          // srrd @$ar1, $acc0.m
    0x26db,          // lrs $acc0.m, @ACYN1
    0x1abe,          // srrd @$ar1, $acc0.m
    0x26d9,          // lrs $acc0.m, @ACCAL
    0x1abe,          // srrd @$ar1, $acc0.m
    0x26d8,          // lrs $acc0.m, @ACCAH
    0x1abe,          // srrd @$ar1, $acc0.m
    // finish_voice:
    0x00de, 0x0214,  // lr $acc0.m, @FLAGS_SMPH
    0x0260, 0x0010,  // ori $acc0.m, #VOICE_FLAGH_END
    0x00fe, 0x0214,  // sr @FLAGS_SMPH, $acc0.m
    0x16c9, 0x0001,  // si @DMACR, #DMA_TO_CPU
    0x02bf, 0x016d,  // call dma_pb_block
    0x16fc, 0xdcd1,  // si @DMBH, #0xdcd1
    0x16fd, 0x0004,  // si @DMBL, #0x0004
    0x16fb, 0x0001,  // si @DIRQ, #0x01
    0x029f, 0x0028,  // jmp recv_cmd
    // dma_pb_block:
    0x00de, 0x0000,  // lr $acc0.m, @PB_MADDRH
    0x00dc, 0x0001,  // lr $acc0.l, @PB_MADDRL
    0x2ece,          // srs @DMAMMEMH, $acc0.m
    0x2ccf,          // srs @DMAMMEML, $acc0.l
    0x16cd, 0x0200,  // si @DMADSPM, #PB_ADDR
    0x16cb, 0x0040,  // si @DMABLEN, #PB_STURCT_SIZE
    // wait_dma_pb:
    0x26c9,          // lrs $acc0.m, @DMACR
    0x02a0, 0x0004,  // andf $acc0.m, #0x04
    0x029c, 0x0177,  // jlnz wait_dma_pb
    0x02df,          // ret
    // dma_data:
    0x2ece,          // srs @DMAMMEMH, $acc0.m
    0x2ccf,          // srs @DMAMMEML, $acc0.l
    0x00e0, 0xffcd,  // sr @DMADSPM, $ar0
    0x00f9, 0xffc9,  // sr @DMACR, $acx1.l
    0x00f8, 0xffcb,  // sr @DMABLEN, $acx0.l
    // wait_dma:
    0x26c9,          // lrs $acc0.m, @DMACR
    0x02a0, 0x0004,  // andf $acc0.m, #0x04
    0x029c, 0x0185,  // jlnz wait_dma
    0x02df,          // ret
    // setup_accl:
    0x2ed1,          // srs @ACFMT, $acc0.m
    0x2fde,          // srs @ACGAN, $acc1.m
    0x193e,          // lrri $acc0.m, @$ar1
    0x2ed4,          // srs @ACSAH, $acc0.m
    0x193e,          // lrri $acc0.m, @$ar1
    0x2ed5,          // srs @ACSAL, $acc0.m
    0x193e,          // lrri $acc0.m, @$ar1
    0x2ed6,          // srs @ACEAH, $acc0.m
    0x193e,          // lrri $acc0.m, @$ar1
    0x2ed7,          // srs @ACEAL, $acc0.m
    0x193e,          // lrri $acc0.m, @$ar1
    0x2ed8,          // srs @ACCAH, $acc0.m
    0x193e,          // lrri $acc0.m, @$ar1
    0x2ed9,          // srs @ACCAL, $acc0.m
    0x193e,          // lrri $acc0.m, @$ar1
    0x2edb,          // srs @ACYN1, $acc0.m
    0x193e,          // lrri $acc0.m, @$ar1
    0x2edc,          // srs @ACYN2, $acc0.m
    0x193e,          // lrri $acc0.m, @$ar1
    0x2eda,          // srs @ACPDS, $acc0.m
    0x16a0, 0x0000,  // si @ACCOEF+0, #0
    0x16a1, 0x0000,  // si @ACCOEF+1, #0
    0x16a2, 0x0000,  // si @ACCOEF+2, #0
    0x16a3, 0x0000,  // si @ACCOEF+3, #0
    0x16a4, 0x0000,  // si @ACCOEF+4, #0
    0x16a5, 0x0000,  // si @ACCOEF+5, #0
    0x16a6, 0x0000,  // si @ACCOEF+6, #0
    0x16a7, 0x0000,  // si @ACCOEF+7, #0
    0x16a8, 0x0000,  // si @ACCOEF+8, #0
    0x16a9, 0x0000,  // si @ACCOEF+9, #0
    0x16aa, 0x0000,  // si @ACCOEF+10, #0
    0x16ab, 0x0000,  // si @ACCOEF+11, #0
    0x16ac, 0x0000,  // si @ACCOEF+12, #0
    0x16ad, 0x0000,  // si @ACCOEF+13, #0
    0x16ae, 0x0000,  // si @ACCOEF+14, #0
    0x16af, 0x0000,  // si @ACCOEF+15, #0
    0x02df,          // ret
    // wait_mail_sent:
    0x26fc,          // lrs $acc0.m, @DMBH
    0x02a0, 0x8000,  // andf $acc0.m, #0x8000
    0x029c, 0x01c0,  // jlnz wait_mail_sent
    0x02df,          // ret
    // wait_mail_recv:
    0x27fe,          // lrs $acc1.m, @CMBH
    0x03c0, 0x8000,  // andcf $acc1.m, #0x8000
    0x029c, 0x01c6,  // jlnz wait_mail_recv
    0x02df,          // ret
    // wait_mail_acc0:
    0x26fe,          // lrs $acc0.m, @CMBH
    0x02c0, 0x8000,  // andcf $acc0.m, #0x8000
    0x029c, 0x01cc,  // jlnz wait_mail_acc0
    0x02df,          // ret
    // wait_mail_acc1:
    0x27fe,          // lrs $acc1.m, @CMBH
    0x03c0, 0x8000,  // andcf $acc1.m, #0x8000
    0x029c, 0x01c6,  // jlnz wait_mail_recv
    0x02df,          // ret
    // exception1:
    0x02ff,          // rti
    // exception2:
    0x02ff,          // rti
    // exception3:
    0x02ff,          // rti
    // exception4:
    0x02ff,          // rti
    // exception5:
    0x8e00,          // s16
    0x1dbe,          // mrr $st1, $acc0.m
    0x26db,          // lrs $acc0.m, @ACYN1
    0x2edb,          // srs @ACYN1, $acc0.m
    0x26dc,          // lrs $acc0.m, @ACYN2
    0x2edc,          // srs @ACYN2, $acc0.m
    0x26da,          // lrs $acc0.m, @ACPDS
    0x2eda,          // srs @ACPDS, $acc0.m
    0x1fcd,          // mrr $acc0.m, $st1
    0x02ff,          // rti
    // exception6:
    0x02ff,          // rti
    // exception7:
    0x02ff,          // rti
    // select_mixer:
    0x012e,          // cw mono_mix
    0x013e,          // cw stereo_mix
    0x012e,          // cw mono_mix
    0x013e,          // cw stereo_mix
    0x0124,          // cw mono_unsigned_mix
    0x0134,          // cw stereo_unsigned_mix
    0x0124,          // cw mono_unsigned_mix
    0x0134,          // cw stereo_unsigned_mix
    // select_format:
    0x0019,          // cw ACCL_FMT_8BIT
    0x0100,          // cw ACCL_GAIN_8BIT
    0x000a,          // cw ACCL_FMT_16BIT
    0x0800,          // cw ACCL_GAIN_16BIT
];

#[cfg(test)]
mod tests {
    #[test]
    fn program_matches_the_assembler() {
        let sum = super::PROGRAM.iter().fold(0_u32, |sum, &word| {
            sum.wrapping_mul(31).wrapping_add(word.into())
        });
        assert_eq!(sum, 0xc4a2_28a9);
    }
}
