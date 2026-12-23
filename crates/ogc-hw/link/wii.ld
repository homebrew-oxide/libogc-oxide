/* Memory layout of a Wii program. The start of the external memory and the area
   for talking to the I/O processor are defaults for when the boot code left no
   other values in low memory. */
SECTIONS { . = 0x80003f00; }
INCLUDE ogc-common.ld
