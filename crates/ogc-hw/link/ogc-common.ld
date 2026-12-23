ENTRY(__ogc_entry)

PHDRS {
	text PT_LOAD FLAGS(5);
	data PT_LOAD FLAGS(6);
	bss  PT_LOAD FLAGS(6);
}

SECTIONS {
	.text : ALIGN(32) {
		KEEP(*(.init))
		*(.text .text.*)
		. = ALIGN(32);
	} :text

	.rodata : ALIGN(32) {
		*(.rodata .rodata.*)
	} :data

	.sdata2 : ALIGN(32) {
		*(.sdata2 .sdata2.* .sbss2 .sbss2.*)
	} :data

	.data : ALIGN(32) {
		*(.data .data.*)
	} :data

	.sdata : ALIGN(32) {
		*(.sdata .sdata.*)
		. = ALIGN(32);
	} :data

	/* The small data registers point to the middle of 64 KB windows. */
	_SDA_BASE_ = ADDR(.sdata) + 0x8000;
	_SDA2_BASE_ = ADDR(.sdata2) + 0x8000;

	.bss (NOLOAD) : ALIGN(32) {
		__bss_start = .;
		*(.sbss .sbss.*)
		*(.bss .bss.*)
		*(COMMON)
		. = ALIGN(32);
		__bss_end = .;
	} :bss

	__ogc_arena_lo = ALIGN(32);

	/DISCARD/ : { *(.eh_frame .eh_frame.* .note.GNU-stack) }
}
