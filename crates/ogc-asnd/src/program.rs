// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2008 Hermes <www.entuwii.net>

//! Program for the signal processor.
//!
//! Each line has the words of one instruction and its source. The program copies
//! the parameters of a voice, mixes 1024 samples of it into its own memory and
//! copies the parameters back. The mails that it takes are in
//! [`Mail`](crate::mixer::Mail).

/// Address of the first instruction. The words before are the exception table.
pub const START: u16 = 0x10;

#[rustfmt::skip]
pub const PROGRAM: [u16; 771] = [
    // AR0: equ 0x00
    // AR1: equ 0x01
    // AR2: equ 0x02
    // AR3: equ 0x03
    // IX0: equ 0x04
    // IX1: equ 0x05
    // IX2: equ 0x06
    // IX3: equ 0x07
    // R08: equ 0x08
    // R09: equ 0x09
    // R0A: equ 0x0a
    // R0B: equ 0x0b
    // ST0: equ 0x0c
    // ST1: equ 0x0d
    // ST2: equ 0x0e
    // ST3: equ 0x0f
    // CONFIG: equ 0x12
    // SR: equ 0x13
    // PRODL: equ 0x14
    // PRODM: equ 0x15
    // PRODH: equ 0x16
    // PRODM2: equ 0x17
    // AXL0: equ 0x18
    // AXL1: equ 0x19
    // AXH0: equ 0x1A
    // AXH1: equ 0x1b
    // ACC0: equ 0x1c
    // ACC1: equ 0x1d
    // ACL0: equ 0x1c
    // ACL1: equ 0x1d
    // ACM0: equ 0x1e
    // ACM1: equ 0x1f
    // ACH0: equ 0x10
    // ACH1: equ 0x11
    // DSCR: equ 0xffc9
    // DSBL: equ 0xffcb
    // DSPA: equ 0xffcd
    // DSMAH: equ 0xffce
    // DSMAL: equ 0xffcf
    // DIRQ: equ 0xfffb
    // DMBH: equ 0xfffc
    // DMBL: equ 0xfffd
    // CMBH: equ 0xfffe
    // CMBL: equ 0xffff
    // DMA_TO_DSP: equ 0
    // DMA_TO_CPU: equ 1
    // NUM_SAMPLES: equ 1024
    // MEM_REG2: equ 0x0
    // MEM_VECTH: equ MEM_REG2
    // MEM_VECTL: equ MEM_REG2+1
    // RETURN: equ MEM_REG2+2
    // MEM_REG: equ MEM_REG2+0x10
    // ADDRH_SND: equ MEM_REG
    // ADDRL_SND: equ MEM_REG+1
    // DELAYH_SND: equ MEM_REG+2
    // DELAYL_SND: equ MEM_REG+3
    // CHAN_REGS: equ MEM_REG+4
    // FLAGSH_SMP: equ CHAN_REGS+0
    // FLAGSL_SMP: equ CHAN_REGS+1
    // ADDRH_SMP: equ CHAN_REGS+2
    // ADDRL_SMP: equ CHAN_REGS+3
    // ADDREH_SMP: equ CHAN_REGS+4
    // ADDREL_SMP: equ CHAN_REGS+5
    // FREQH_SMP: equ CHAN_REGS+6
    // FREQL_SMP: equ CHAN_REGS+7
    // SMP_L: equ CHAN_REGS+8
    // SMP_R: equ CHAN_REGS+9
    // COUNTERH_SMP: equ CHAN_REGS+10
    // COUNTERL_SMP: equ CHAN_REGS+11
    // LEFT_VOLUME: equ CHAN_REGS+12
    // RIGHT_VOLUME: equ CHAN_REGS+13
    // ADDR2H_SMP: equ CHAN_REGS+14
    // ADDR2L_SMP: equ CHAN_REGS+15
    // ADDR2EH_SMP: equ CHAN_REGS+16
    // ADDR2EL_SMP: equ CHAN_REGS+17
    // LEFT_VOLUME2: equ CHAN_REGS+18
    // RIGHT_VOLUME2: equ CHAN_REGS+19
    // BACKUPH_SMP: equ CHAN_REGS+20
    // BACKUPL_SMP: equ CHAN_REGS+21
    // MEM_SAMP: equ CHAN_REGS+0x20
    // data_end: equ MEM_SAMP+0x20
    // MEM_SND: equ data_end
    0x029f, 0x02e0,  // jmp exception0
    0x029f, 0x02e1,  // jmp exception1
    0x029f, 0x02e2,  // jmp exception2
    0x029f, 0x02e3,  // jmp exception3
    0x029f, 0x02e4,  // jmp exception4
    0x029f, 0x02e5,  // jmp exception5
    0x029f, 0x02e6,  // jmp exception6
    0x029f, 0x02e7,  // jmp exception7
    0x0092, 0x00ff,  // lri $CONFIG, #0xff
    0x0093, 0x0000,  // lri $SR, #0
    0x8e00,          // s16
    0x8c00,          // clr15
    0x8b00,          // m0
    // main:
    0x16fc, 0xdcd1,  // si @DMBH, #0xdcd1
    0x16fd, 0x0000,  // si @DMBL, #0x0000
    0x16fb, 0x0001,  // si @DIRQ, #1
    // recv_cmd:
    0x02bf, 0x02a7,  // call wait_for_dsp_mail
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x16fc, 0xdcd1,  // si @DMBH, #0xdcd1
    0x8100,          // clr $ACC0
    0x009e, 0xcdd1,  // lri $ACM0, #0xcdd1
    0x8200,          // cmp
    0x0295, 0x0057,  // jeq sys_command
    0x8900,          // clr $ACC1
    0x27ff,          // lrs $ACM1, @CMBL
    0x0380, 0x0111,  // cmpi $ACM1, #0x111
    0x0295, 0x00af,  // jeq input_samples
    0x0380, 0x0112,  // cmpi $ACM1, #0x112
    0x0295, 0x00d0,  // jeq input_samples2
    0x0380, 0x0123,  // cmpi $ACM1, #0x123
    0x0295, 0x00a2,  // jeq get_data_addr
    0x0380, 0x0222,  // cmpi $ACM1, #0x222
    0x0295, 0x00ee,  // jeq input_next_samples
    0x0380, 0x0666,  // cmpi $ACM1, #0x666
    0x0295, 0x0091,  // jeq send_samples
    0x0380, 0x0777,  // cmpi $ACM1, #0x777
    0x0295, 0x02e8,  // jeq rom_dump_word
    0x0380, 0x0888,  // cmpi $ACM1, #0x888
    0x0295, 0x02f7,  // jeq polla_loca
    0x0380, 0x0999,  // cmpi $ACM1, #0x999
    0x0295, 0x0051,  // jeq task_terminate
    0x16fd, 0x0004,  // si @DMBL, #0x0004
    0x16fb, 0x0001,  // si @DIRQ, #0x1
    0x029f, 0x001d,  // jmp recv_cmd
    // task_terminate:
    0x16fd, 0x0003,  // si @DMBL, #0x0003
    0x16fb, 0x0001,  // si @DIRQ, #0x1
    0x029f, 0x001d,  // jmp recv_cmd
    // sys_command:
    0x8900,          // clr $ACC1
    0x27ff,          // lrs $ACM1, @CMBL
    0x0380, 0x0001,  // cmpi $ACM1, #0x0001
    0x0295, 0x0063,  // jeq run_nexttask
    0x0380, 0x0002,  // cmpi $ACM1, #0x0002
    0x0295, 0x8000,  // jeq 0x8000
    0x029f, 0x001d,  // jmp recv_cmd
    // run_nexttask:
    0x8e00,          // s16
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x25ff,          // lrs $29, @CMBL
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x25ff,          // lrs $29, @CMBL
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x25ff,          // lrs $29, @CMBL
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x00c5, 0xffff,  // lr $5, @CMBL
    0x0340, 0x0fff,  // andi $31, #0x0fff
    0x1c9f,          // mrr $4, $31
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x00c7, 0xffff,  // lr $7, @CMBL
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x00c6, 0xffff,  // lr $6, @CMBL
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x00c0, 0xffff,  // lr $0, @CMBL
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x20ff,          // lrs $24, @CMBL
    0x0340, 0x0fff,  // andi $31, #0x0fff
    0x1f5f,          // mrr $26, $31
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x21ff,          // lrs $25, @CMBL
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x23ff,          // lrs $27, @CMBL
    0x1205,          // sbclr #0x05
    0x1206,          // sbclr #0x06
    0x029f, 0x80b5,  // jmp 0x80b5
    0x0021,          // halt
    // send_samples:
    0x0080, 0x0054,  // lri $AR0, #MEM_SND
    0x0901,          // lris $AXL1, #DMA_TO_CPU
    0x0098, 0x1000,  // lri $AXL0, #NUM_SAMPLES*4
    0x00de, 0x0010,  // lr $ACM0, @ADDRH_SND
    0x00dc, 0x0011,  // lr $ACL0, @ADDRL_SND
    0x02bf, 0x0297,  // call do_dma
    0x16fd, 0x0004,  // si @DMBL, #0x0004
    0x16fb, 0x0001,  // si @DIRQ, #0x1
    0x029f, 0x001d,  // jmp recv_cmd
    // get_data_addr:
    0x02bf, 0x02ad,  // call wait_for_cpu_mail
    0x26fe,          // lrs $ACM0, @CMBH
    0x00dc, 0xffff,  // lr $ACL0, @CMBL
    0x00fe, 0x0000,  // sr @MEM_VECTH, $ACM0
    0x00fc, 0x0001,  // sr @MEM_VECTL, $ACL0
    0x16fb, 0x0000,  // si @DIRQ, #0x0
    0x029f, 0x001d,  // jmp recv_cmd
    // input_samples:
    0x8100,          // clr $ACC0
    0x00de, 0x0000,  // lr $ACM0, @MEM_VECTH
    0x00dc, 0x0001,  // lr $ACL0, @MEM_VECTL
    0x0804,          // lris $AXL0, #0x0004
    0x00f8, 0x0002,  // sr @RETURN, $AXL0
    0x16fb, 0x0000,  // si @DIRQ, #0x0000
    0x0080, 0x0010,  // lri $AR0, #MEM_REG
    0x0900,          // lris $AXL1, #DMA_TO_DSP
    0x0840,          // lris $AXL0, #64
    0x02bf, 0x0297,  // call do_dma
    0x0081, 0x0054,  // lri $AR1, #MEM_SND
    0x009d, 0x0000,  // lri $ACL1, #0
    0x0098, 0x0400,  // lri $AXL0, #NUM_SAMPLES
    0x0078, 0x00c9,  // bloop $AXL0, loop_get1
    0x1b3d,          // srri @$AR1, $ACL1
    0x1b3d,          // srri @$AR1, $ACL1
    // loop_get1:
    0x0000,          // nop
    0x00de, 0x0010,  // lr $ACM0, @ADDRH_SND
    0x00dc, 0x0011,  // lr $ACL0, @ADDRL_SND
    0x029f, 0x00fe,  // jmp start_main
    // input_samples2:
    0x8100,          // clr $ACC0
    0x00de, 0x0000,  // lr $ACM0, @MEM_VECTH
    0x00dc, 0x0001,  // lr $ACL0, @MEM_VECTL
    0x0804,          // lris $AXL0, #0x0004
    0x00f8, 0x0002,  // sr @RETURN, $AXL0
    0x16fb, 0x0000,  // si @DIRQ, #0x0000
    0x0080, 0x0010,  // lri $AR0, #MEM_REG
    0x0099, 0x0000,  // lri $AXL1, #DMA_TO_DSP
    0x0840,          // lris $AXL0, #64
    0x02bf, 0x0297,  // call do_dma
    0x00de, 0x0010,  // lr $ACM0, @ADDRH_SND
    0x00dc, 0x0011,  // lr $ACL0, @ADDRL_SND
    0x0080, 0x0054,  // lri $AR0, #MEM_SND
    0x0900,          // lris $AXL1, #DMA_TO_DSP
    0x0098, 0x1000,  // lri $AXL0, #NUM_SAMPLES*4
    0x02bf, 0x0297,  // call do_dma
    0x029f, 0x00fe,  // jmp start_main
    // input_next_samples:
    0x8100,          // clr $ACC0
    0x00de, 0x0000,  // lr $ACM0, @MEM_VECTH
    0x00dc, 0x0001,  // lr $ACL0, @MEM_VECTL
    0x0804,          // lris $AXL0, #0x0004
    0x00f8, 0x0002,  // sr @RETURN, $AXL0
    0x16fb, 0x0000,  // si @DIRQ, #0x0000
    0x0080, 0x0010,  // lri $AR0, #MEM_REG
    0x0900,          // lris $AXL1, #DMA_TO_DSP
    0x0840,          // lris $AXL0, #64
    0x02bf, 0x0297,  // call do_dma
    // start_main:
    0x0088, 0xbb80,  // lri $R08, #48000
    0x00da, 0x001d,  // lr $AXH0, @SMP_R
    0x00db, 0x001c,  // lr $AXH1, @SMP_L
    0x00df, 0x0015,  // lr $ACM1, @FLAGSL_SMP
    0x0340, 0x0007,  // andi $ACM1, #0x7
    0x0300, 0x01d8,  // addi $ACM1, #sample_selector
    0x1c7f,          // mrr $AR3, $ACM1
    0x0313,          // ilrr $ACM1, @$AR3
    0x1c7f,          // mrr $AR3, $ACM1
    0x8100,          // clr $ACC0
    0x00de, 0x0015,  // lr $ACM0, @FLAGSL_SMP
    0x02c0, 0x0200,  // andcf $ACM0, #0x200
    0x029d, 0x0251,  // jlz end_main
    0x00de, 0x0016,  // lr $ACM0, @ADDRH_SMP
    0x00dc, 0x0017,  // lr $ACL0, @ADDRL_SMP
    0xb100,          // tst $ACC0
    0x0294, 0x0123,  // jne do_not_change1
    0x0804,          // lris $AXL0, #0x0004
    0x00f8, 0x0002,  // sr @RETURN, $AXL0
    0x02bf, 0x0266,  // call change_buffer
    0xb100,          // tst $ACC0
    0x0295, 0x0249,  // jeq save_datas_end
    // do_not_change1:
    0x1cde,          // mrr $IX2, $ACM0
    0x1cfc,          // mrr $IX3, $ACL0
    0x00ca, 0x0018,  // lr $r0a, @ADDREH_SMP
    0x00cb, 0x0019,  // lr $r0b, @ADDREL_SMP
    0x0081, 0x0054,  // lri $AR1, #MEM_SND
    0x0098, 0x0400,  // lri $AXL0, #NUM_SAMPLES
    0x8100,          // clr $ACC0
    0x8900,          // clr $ACC1
    0x00d0, 0x0012,  // lr $ACH0, @DELAYH_SND
    0x00de, 0x0013,  // lr $ACM0, @DELAYL_SND
    0xb100,          // tst $ACC0
    0x0295, 0x0150,  // jeq no_delay
    0x0a00,          // lris $AXH0, #0
    0x0b00,          // lris $AXH1, #0
    0x1ff8,          // mrr $ACM1, $AXL0
    // l_delay:
    0x0009,          // iar $AR1
    0x0009,          // iar $AR1
    0x7900,          // decm $ACM1
    0x0295, 0x0143,  // jeq exit_delay1
    0x7800,          // decm $ACM0
    0x0295, 0x014b,  // jeq exit_delay2
    0x029f, 0x0139,  // jmp l_delay
    // exit_delay1:
    0x7800,          // decm $ACM0
    0x00f0, 0x0012,  // sr @DELAYH_SND, $ACH0
    0x00fe, 0x0013,  // sr @DELAYL_SND, $ACM0
    0x0800,          // lris $AXL0, #0
    0x029f, 0x0150,  // jmp no_delay
    // exit_delay2:
    0x00f0, 0x0012,  // sr @DELAYH_SND, $ACH0
    0x00fe, 0x0013,  // sr @DELAYL_SND, $ACM0
    0x1f1d,          // mrr $AXL0, $ACL1
    // no_delay:
    0x16c9, 0x0000,  // si @DSCR, #DMA_TO_DSP
    0x02bf, 0x02b3,  // call load_smp_addr_align
    0x00c4, 0x0020,  // lr $IX0, @LEFT_VOLUME
    0x00c5, 0x0021,  // lr $IX1, @RIGHT_VOLUME
    0x8100,          // clr $ACC0
    0x00d0, 0x001a,  // lr $ACH0, @FREQH_SMP
    0x00de, 0x001b,  // lr $ACM0, @FREQL_SMP
    0x8900,          // clr $ACC1
    0x1fe8,          // mrr $ACM1, $R08
    0x8200,          // cmp
    0x0080, 0x01c3,  // lri $AR0, #get_sample
    0x0272,          // ifgt
    0x0080, 0x01a2,  // lri $AR0, #get_sample2
    0x0078, 0x023d,  // bloop $AXL0, loop_end
    0x183c,          // lrr $ACL0, @$AR1
    0x6b00,          // movax $ACC1, $ACX1
    0x1498,          // asl $ACC0, #24
    0x14f8,          // asr $ACC0, #8
    0x4c00,          // add $ACC0, $ACC1
    0x0280, 0x7fff,  // cmpi $ACM0, #32767
    0x0293, 0x0174,  // jle right_skip
    0x009e, 0x7fff,  // lri $ACM0, #32767
    0x029f, 0x0179,  // jmp right_skip2
    // right_skip:
    0x0280, 0x8000,  // cmpi $ACM0, #-32768
    0x0273,          // ifle
    0x009e, 0x8000,  // lri $ACM0, #-32768
    // right_skip2:
    0x1b3e,          // srri @$AR1, $ACM0
    0x183c,          // lrr $ACL0, @$AR1
    0x6900,          // movax $ACC1, $ACX0
    0x1498,          // asl $ACC0, #24
    0x14f8,          // asr $ACC0, #8
    0x4c00,          // add $ACC0, $ACC1
    0x0280, 0x7fff,  // cmpi $ACM0, #32767
    0x0293, 0x0187,  // jle left_skip
    0x009e, 0x7fff,  // lri $ACM0, #32767
    0x029f, 0x018c,  // jmp left_skip2
    // left_skip:
    0x0280, 0x8000,  // cmpi $ACM0, #-32768
    0x0273,          // ifle
    0x009e, 0x8000,  // lri $ACM0, #-32768
    // left_skip2:
    0x1b3e,          // srri @$AR1, $ACM0
    0x8900,          // clr $ACC1
    0x00d1, 0x001e,  // lr $ACH1, @COUNTERH_SMP
    0x00df, 0x001f,  // lr $ACM1, @COUNTERL_SMP
    0x8100,          // clr $ACC0
    0x00d0, 0x001a,  // lr $ACH0, @FREQH_SMP
    0x00de, 0x001b,  // lr $ACM0, @FREQL_SMP
    0x4d00,          // add $ACC1, $ACC0
    0x8100,          // clr $ACC0
    0x1fc8,          // mrr $ACM0, $R08
    0x8200,          // cmp
    0x1706,          // jrnc $AR0
    0x00f1, 0x001e,  // sr @COUNTERH_SMP, $ACH1
    0x00ff, 0x001f,  // sr @COUNTERL_SMP, $ACM1
    0x029f, 0x023d,  // jmp loop_end
    // get_sample2:
    0x5d00,          // sub $ACC1, $ACC0
    0x8100,          // clr $ACC0
    0x1fc6,          // mrr $ACM0, $IX2
    0x1f87,          // mrr $ACL0, $IX3
    0x00d9, 0x0014,  // lr $AXL1, @FLAGSH_SMP
    0x7200,          // addaxl $ACC0, $AXL1
    0x1cde,          // mrr $IX2, $ACM0
    0x1cfc,          // mrr $IX3, $ACL0
    0x1fdc,          // mrr $ACM0, $ACL0
    0x02a0, 0x001f,  // andf $ACM0, #0x1f
    0x02bd, 0x02b3,  // calllz load_smp_addr_align
    0x8100,          // clr $ACC0
    0x1fc8,          // mrr $ACM0, $R08
    0x8200,          // cmp
    0x0293, 0x01a2,  // jle get_sample2
    0x00f1, 0x001e,  // sr @COUNTERH_SMP, $ACH1
    0x00ff, 0x001f,  // sr @COUNTERL_SMP, $ACM1
    0x1fc6,          // mrr $ACM0, $IX2
    0x1f87,          // mrr $ACL0, $IX3
    0x8900,          // clr $ACC1
    0x1fea,          // mrr $ACM1, $r0a
    0x1fab,          // mrr $ACL1, $r0b
    0x8200,          // cmp
    0x0297, 0x01e0,  // jc get_new_buffer
    0x029f, 0x02c6,  // jmp jump_load_smp_addr
    // get_sample:
    0x5d00,          // sub $ACC1, $ACC0
    0x00f1, 0x001e,  // sr @COUNTERH_SMP, $ACH1
    0x00ff, 0x001f,  // sr @COUNTERL_SMP, $ACM1
    0x8100,          // clr $ACC0
    0x1fc6,          // mrr $ACM0, $IX2
    0x1f87,          // mrr $ACL0, $IX3
    0x00d9, 0x0014,  // lr $AXL1, @FLAGSH_SMP
    0x7200,          // addaxl $ACC0, $AXL1
    0x8900,          // clr $ACC1
    0x1fea,          // mrr $ACM1, $r0a
    0x1fab,          // mrr $ACL1, $r0b
    0x8200,          // cmp
    0x0297, 0x01e0,  // jc get_new_buffer
    0x1cde,          // mrr $IX2, $ACM0
    0x1cfc,          // mrr $IX3, $ACL0
    0x029f, 0x02c6,  // jmp jump_load_smp_addr
    // sample_selector:
    0x01f0,          // cw mono_8bits
    0x0204,          // cw mono_16bits
    0x01fb,          // cw stereo_8bits
    0x0208,          // cw stereo_16bits
    0x020c,          // cw mono_8bits_unsigned
    0x0219,          // cw mono_16bits_le
    0x0220,          // cw stereo_8bits_unsigned
    0x022b,          // cw stereo_16bits_le
    // get_new_buffer:
    0x0804,          // lris $AXL0, #0x0004
    0x00f8, 0x0002,  // sr @RETURN, $AXL0
    0x02bf, 0x0266,  // call change_buffer
    0xb100,          // tst $acc0
    0x0295, 0x01ec,  // jeq zero_samples
    0x02bf, 0x02b3,  // call load_smp_addr_align
    0x029f, 0x02c6,  // jmp jump_load_smp_addr
    // zero_samples:
    0x0a00,          // lris $AXH0, #0
    0x0b00,          // lris $AXH1, #0
    0x029f, 0x0233,  // jmp out_samp
    // mono_8bits:
    0x1fe7,          // mrr $ACM1, $IX3
    0x195c,          // lrri $ACL0, @$AR2
    0x03a0, 0x0001,  // andf $ACM1, #0x1
    0x027d,          // iflz
    0x1478,          // lsr $ACC0, #8
    0x1408,          // lsl $ACC0, #8
    0x1f7c,          // mrr $AXH1, $ACL0
    0x1f5c,          // mrr $AXH0, $ACL0
    0x029f, 0x0233,  // jmp out_samp
    // stereo_8bits:
    0x195c,          // lrri $ACL0, @$AR2
    0x1fdc,          // mrr $ACM0, $ACL0
    0x0240, 0xff00,  // andi $ACM0, #0xff00
    0x1f5e,          // mrr $AXH0, $ACM0
    0x1408,          // lsl $ACC0, #8
    0x1f7c,          // mrr $AXH1, $ACL0
    0x029f, 0x0233,  // jmp out_samp
    // mono_16bits:
    0x195b,          // lrri $AXH1, @$AR2
    0x1f5b,          // mrr $AXH0, $AXH1
    0x029f, 0x0233,  // jmp out_samp
    // stereo_16bits:
    0x195a,          // lrri $AXH0, @$AR2
    0x195b,          // lrri $AXH1, @$AR2
    0x029f, 0x0233,  // jmp out_samp
    // mono_8bits_unsigned:
    0x1fe7,          // mrr $ACM1, $IX3
    0x195c,          // lrri $ACL0, @$AR2
    0x03a0, 0x0001,  // andf $ACM1, #0x1
    0x027d,          // iflz
    0x1478,          // lsr $ACL0, #8
    0x1418,          // lsl $ACC0, #24
    0x0220, 0x8000,  // xori $ACM0, #0x8000
    0x1f7e,          // mrr $AXH1, $ACM0
    0x1f5e,          // mrr $AXH0, $ACM0
    0x029f, 0x0233,  // jmp out_samp
    // mono_16bits_le:
    0x195e,          // lrri $ACM0, @$AR2
    0x1f9e,          // mrr $ACL0, $ACM0
    0x1408,          // lsl $ACC0, #8
    0x1f7e,          // mrr $AXH1, $ACM0
    0x1f5e,          // mrr $AXH0, $ACM0
    0x029f, 0x0233,  // jmp out_samp
    // stereo_8bits_unsigned:
    0x195e,          // lrri $ACM0, @$AR2
    0x0220, 0x8080,  // xori $ACM0, #0x8080
    0x1f9e,          // mrr $ACL0, $ACM0
    0x0240, 0xff00,  // andi $ACM0, #0xff00
    0x1f5e,          // mrr $AXH0, $ACM0
    0x1408,          // lsl $ACC0, #8
    0x1f7c,          // mrr $AXH1, $ACL0
    0x029f, 0x0233,  // jmp out_samp
    // stereo_16bits_le:
    0x195e,          // lrri $ACM0, @$AR2
    0x195f,          // lrri $ACM1, @$AR2
    0x1fbf,          // mrr $ACL1, $ACM1
    0x1f9e,          // mrr $ACL0, $ACM0
    0x1508,          // lsl $ACC1, #8
    0x1408,          // lsl $ACC0, #8
    0x1f7f,          // mrr $AXH1, $ACM1
    0x1f5e,          // mrr $AXH0, $ACM0
    // out_samp:
    0x1f04,          // mrr $AXL0, $IX0
    0x9000,          // mul $AXL0, $AXH0
    0x6e00,          // movp $ACC0
    0x14f8,          // asr $ACC0, #8
    0x1f5c,          // mrr $AXH0, $ACL0
    0x1f25,          // mrr $AXL1, $IX1
    0x9800,          // mul $AXL1, $AXH1
    0x6e00,          // movp $ACC0
    0x14f8,          // asr $ACC0, #8
    0x1f7c,          // mrr $AXH1, $ACL0
    // loop_end:
    0x0000,          // nop
    // end_process:
    0x8100,          // clr $ACC0
    0x1fc6,          // mrr $ACM0, $IX2
    0x1f87,          // mrr $ACL0, $IX3
    0xb100,          // tst $ACC0
    0x0294, 0x0249,  // jne save_datas_end
    0x0804,          // lris $AXL0, #0x0004
    0x00f8, 0x0002,  // sr @RETURN, $AXL0
    0x02bf, 0x0266,  // call change_buffer
    // save_datas_end:
    0x00e6, 0x0016,  // sr @ADDRH_SMP, $IX2
    0x00e7, 0x0017,  // sr @ADDRL_SMP, $IX3
    0x00fa, 0x001d,  // sr @SMP_R, $AXH0
    0x00fb, 0x001c,  // sr @SMP_L, $AXH1
    // end_main:
    0x8100,          // clr $ACC0
    0x00de, 0x0000,  // lr $ACM0, @MEM_VECTH
    0x00dc, 0x0001,  // lr $ACL0, @MEM_VECTL
    0x0080, 0x0010,  // lri $AR0, #MEM_REG
    0x0901,          // lris $AXL1, #DMA_TO_CPU
    0x0840,          // lris $AXL0, #64
    0x02bf, 0x0297,  // call do_dma
    0x16fc, 0xdcd1,  // si @DMBH, #0xdcd1
    0x00dc, 0x0002,  // lr $ACL0, @RETURN
    0x00fc, 0xfffd,  // sr @DMBL, $ACL0
    0x16fb, 0x0001,  // si @DIRQ, #0x1
    0x029f, 0x001d,  // jmp recv_cmd
    // change_buffer:
    0x8100,          // clr $ACC0
    0x00de, 0x0026,  // lr $ACM0, @LEFT_VOLUME2
    0x00dc, 0x0027,  // lr $ACL0, @RIGHT_VOLUME2
    0x00fe, 0x0020,  // sr @LEFT_VOLUME, $ACM0
    0x00fc, 0x0021,  // sr @RIGHT_VOLUME, $ACL0
    0x1c9e,          // mrr $IX0, $ACM0
    0x1cbc,          // mrr $IX1, $ACL0
    0x00de, 0x0024,  // lr $ACM0, @ADDR2EH_SMP
    0x00dc, 0x0025,  // lr $ACL0, @ADDR2EL_SMP
    0x00fe, 0x0018,  // sr @ADDREH_SMP, $ACM0
    0x00fc, 0x0019,  // sr @ADDREL_SMP, $ACL0
    0x1d5e,          // mrr $r0a, $ACM0
    0x1d7c,          // mrr $r0b, $ACL0
    0x00de, 0x0022,  // lr $ACM0, @ADDR2H_SMP
    0x00dc, 0x0023,  // lr $ACL0, @ADDR2L_SMP
    0x00fe, 0x0016,  // sr @ADDRH_SMP, $ACM0
    0x00fc, 0x0017,  // sr @ADDRL_SMP, $ACL0
    0x00fe, 0x0028,  // sr @BACKUPH_SMP, $ACM0
    0x00fc, 0x0029,  // sr @BACKUPL_SMP, $ACL0
    0x1cde,          // mrr $IX2, $ACM0
    0x1cfc,          // mrr $IX3, $ACL0
    0x00df, 0x0015,  // lr $ACM1, @FLAGSL_SMP
    0x03c0, 0x0100,  // andcf $ACM1, #0x100
    0x02dd,          // retlz
    0x00f0, 0x0022,  // sr @ADDR2H_SMP, $ACH0
    0x00f0, 0x0023,  // sr @ADDR2L_SMP, $ACH0
    0x00f0, 0x0024,  // sr @ADDR2EH_SMP, $ACH0
    0x00f0, 0x0025,  // sr @ADDR2EL_SMP, $ACH0
    0x02df,          // ret
    // do_dma:
    0x00fe, 0xffce,  // sr @DSMAH, $ACM0
    0x00fc, 0xffcf,  // sr @DSMAL, $ACL0
    0x00e0, 0xffcd,  // sr @DSPA, $AR0
    0x00f9, 0xffc9,  // sr @DSCR, $AXL1
    0x00f8, 0xffcb,  // sr @DSBL, $AXL0
    // wait_dma:
    0x27c9,          // lrs $ACM1, @DSCR
    0x03c0, 0x0004,  // andcf $ACM1, #0x4
    0x029d, 0x02a1,  // jlz wait_dma
    0x02df,          // ret
    // wait_for_dsp_mail:
    0x27fc,          // lrs $ACM1, @DMBH
    0x03c0, 0x8000,  // andcf $ACM1, #0x8000
    0x029d, 0x02a7,  // jlz wait_for_dsp_mail
    0x02df,          // ret
    // wait_for_cpu_mail:
    0x27fe,          // lrs $ACM1, @cmbh
    0x03c0, 0x8000,  // andcf $ACM1, #0x8000
    0x029c, 0x02ad,  // jlnz wait_for_cpu_mail
    0x02df,          // ret
    // load_smp_addr_align:
    0x1f87,          // mrr $ACL0, $IX3
    0x147b,          // lsr $ACC0, #5
    0x1405,          // lsl $ACC0, #5
    0x00e6, 0xffce,  // sr @DSMAH, $IX2
    0x00fc, 0xffcf,  // sr @DSMAL, $ACL0
    0x16cd, 0x0034,  // si @DSPA, #MEM_SAMP
    0x16cb, 0x0020,  // si @DSBL, #0x20
    // wait_dma1:
    0x26c9,          // lrs $ACM0, @DSCR
    0x02c0, 0x0004,  // andcf $ACM0, #0x4
    0x029d, 0x02be,  // jlz wait_dma1
    0x0082, 0x0034,  // lri $AR2, #MEM_SAMP
    0x02df,          // ret
    // jump_load_smp_addr:
    0x1fc7,          // mrr $ACM0, $IX3
    0x14ff,          // asr $ACC0, #1
    0x0240, 0x000f,  // andi $ACM0, #0xf
    0x0295, 0x02d0,  // jeq jump_load_smp_dma
    0x0200, 0x0034,  // addi $ACM0, #MEM_SAMP
    0x1c5e,          // mrr $AR2, $ACM0
    0x176f,          // jmpr $AR3
    // jump_load_smp_dma:
    0x00e6, 0xffce,  // sr @DSMAH, $IX2
    0x00e7, 0xffcf,  // sr @DSMAL, $IX3
    0x16cd, 0x0034,  // si @DSPA, #MEM_SAMP
    0x16cb, 0x0020,  // si @DSBL, #0x20
    // wait_dma2:
    0x26c9,          // lrs $ACM0, @DSCR
    0x02c0, 0x0004,  // andcf $ACM0, #0x4
    0x029d, 0x02d8,  // jlz wait_dma2
    0x0082, 0x0034,  // lri $AR2, #MEM_SAMP
    0x176f,          // jmpr $AR3
    // exception0:
    0x02ff,          // rti
    // exception1:
    0x02ff,          // rti
    // exception2:
    0x02ff,          // rti
    // exception3:
    0x02ff,          // rti
    // exception4:
    0x02ff,          // rti
    // exception5:
    0x02ff,          // rti
    // exception6:
    0x02ff,          // rti
    // exception7:
    0x02ff,          // rti
    // rom_dump_word:
    0x8100,          // clr $ACC0
    0x00de, 0xfffe,  // lr $ACM0, @CMBH
    0x0260, 0x8000,  // ori $ACM0, #0x8000
    0x1c1e,          // mrr $AR0, $ACM0
    0x8100,          // clr $ACC0
    0x0210,          // ilrr $ACM0, @$AR0
    0x00fc, 0xfffc,  // sr @DMBH, $ACL0
    0x00fe, 0xfffd,  // sr @DMBL, $ACM0
    0x8100,          // clr $ACC0
    0x029f, 0x001d,  // jmp recv_cmd
    // polla_loca:
    0x8100,          // clr $ACC0
    0x009e, 0x0000,  // lri $acm0, #0x0
    0x02a0, 0x0001,  // andf $acm0, #0x1
    0x00f3, 0xfffc,  // sr @DMBH, $sr
    0x00fe, 0xfffd,  // sr @DMBL, $acm0
    0x8100,          // clr $ACC0
    0x029f, 0x001d,  // jmp recv_cmd
];

#[cfg(test)]
mod tests {
    #[test]
    fn program_matches_the_assembler() {
        let sum = super::PROGRAM.iter().fold(0_u32, |sum, &word| {
            sum.wrapping_mul(31).wrapping_add(word.into())
        });
        assert_eq!(sum, 0x0fd5_01b6);
    }
}
