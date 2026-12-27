SECTIONS
{
  .android_thread_slots : { KEEP(*(.android_thread_slots)) }
}
INSERT BEFORE .tdata;
