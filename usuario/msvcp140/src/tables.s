# What the classes of the library have as data: the tables of virtual functions, each one after the
# description of its class (what the compiler needs for `dynamic_cast`, `typeid` and `catch`), the
# tables of virtual bases, the identifiers of the facets and the standard streams.
#
# The names in quotes are those of the C++ compiler. The others are for the Rust code.

.section .rdata,"dr"
.p2align 4

# --- Types ---

.section .data,"dw"
.p2align 3
.p2align 3
"type .?AV?$basic_streambuf@DU?$char_traits@D@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_streambuf@DU?$char_traits@D@std@@@std@@"
.p2align 3
"type .?AV?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@"
.p2align 3
"type .?AV?$basic_streambuf@GU?$char_traits@G@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_streambuf@GU?$char_traits@G@std@@@std@@"
.p2align 3
"type .?AV?$basic_ios@DU?$char_traits@D@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_ios@DU?$char_traits@D@std@@@std@@"
.p2align 3
"type .?AVios_base@std@@": .quad type_info_table, 0
    .asciz ".?AVios_base@std@@"
.p2align 3
"type .?AV?$_Iosb@H@std@@": .quad type_info_table, 0
    .asciz ".?AV?$_Iosb@H@std@@"
.p2align 3
"type .?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@"
.p2align 3
"type .?AV?$basic_ios@GU?$char_traits@G@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_ios@GU?$char_traits@G@std@@@std@@"
.p2align 3
"type .?AV?$basic_istream@DU?$char_traits@D@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_istream@DU?$char_traits@D@std@@@std@@"
.p2align 3
"type .?AV?$basic_istream@_WU?$char_traits@_W@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_istream@_WU?$char_traits@_W@std@@@std@@"
.p2align 3
"type .?AV?$basic_istream@GU?$char_traits@G@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_istream@GU?$char_traits@G@std@@@std@@"
.p2align 3
"type .?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@"
.p2align 3
"type .?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@"
.p2align 3
"type .?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@"
.p2align 3
"type .?AV?$basic_iostream@DU?$char_traits@D@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_iostream@DU?$char_traits@D@std@@@std@@"
.p2align 3
"type .?AV?$basic_iostream@_WU?$char_traits@_W@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_iostream@_WU?$char_traits@_W@std@@@std@@"
.p2align 3
"type .?AV?$basic_iostream@GU?$char_traits@G@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_iostream@GU?$char_traits@G@std@@@std@@"
.p2align 3
"type .?AV?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
.p2align 3
"type .?AVfacet@locale@std@@": .quad type_info_table, 0
    .asciz ".?AVfacet@locale@std@@"
.p2align 3
"type .?AV_Facet_base@std@@": .quad type_info_table, 0
    .asciz ".?AV_Facet_base@std@@"
.p2align 3
"type .?AU_Crt_new_delete@std@@": .quad type_info_table, 0
    .asciz ".?AU_Crt_new_delete@std@@"
.p2align 3
"type .?AV?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
.p2align 3
"type .?AV?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
.p2align 3
"type .?AV?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
.p2align 3
"type .?AV?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
.p2align 3
"type .?AV?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
.p2align 3
"type .?AV?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
.p2align 3
"type .?AUtime_base@std@@": .quad type_info_table, 0
    .asciz ".?AUtime_base@std@@"
.p2align 3
"type .?AV?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
.p2align 3
"type .?AV?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
.p2align 3
"type .?AV?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
.p2align 3
"type .?AV?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
.p2align 3
"type .?AV?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
.p2align 3
"type .?AV?$ctype@D@std@@": .quad type_info_table, 0
    .asciz ".?AV?$ctype@D@std@@"
.p2align 3
"type .?AUctype_base@std@@": .quad type_info_table, 0
    .asciz ".?AUctype_base@std@@"
.p2align 3
"type .?AV?$ctype@_W@std@@": .quad type_info_table, 0
    .asciz ".?AV?$ctype@_W@std@@"
.p2align 3
"type .?AV?$ctype@G@std@@": .quad type_info_table, 0
    .asciz ".?AV?$ctype@G@std@@"
.p2align 3
"type .?AV?$codecvt@_WDU_Mbstatet@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$codecvt@_WDU_Mbstatet@@@std@@"
.p2align 3
"type .?AVcodecvt_base@std@@": .quad type_info_table, 0
    .asciz ".?AVcodecvt_base@std@@"
.p2align 3
"type .?AV?$codecvt@GDU_Mbstatet@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$codecvt@GDU_Mbstatet@@@std@@"
.p2align 3
"type .?AV?$codecvt@DDU_Mbstatet@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$codecvt@DDU_Mbstatet@@@std@@"
.p2align 3
"type .?AV?$codecvt@_SDU_Mbstatet@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$codecvt@_SDU_Mbstatet@@@std@@"
.p2align 3
"type .?AV?$codecvt@_UDU_Mbstatet@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$codecvt@_UDU_Mbstatet@@@std@@"
.p2align 3
"type .?AV_Locimp@locale@std@@": .quad type_info_table, 0
    .asciz ".?AV_Locimp@locale@std@@"
.p2align 3
"type .?AV?$basic_filebuf@DU?$char_traits@D@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_filebuf@DU?$char_traits@D@std@@@std@@"
.p2align 3
"type .?AV?$numpunct@D@std@@": .quad type_info_table, 0
    .asciz ".?AV?$numpunct@D@std@@"
.p2align 3
"type .?AV?$collate@D@std@@": .quad type_info_table, 0
    .asciz ".?AV?$collate@D@std@@"
.p2align 3
"type .?AV?$messages@D@std@@": .quad type_info_table, 0
    .asciz ".?AV?$messages@D@std@@"
.p2align 3
"type .?AUmessages_base@std@@": .quad type_info_table, 0
    .asciz ".?AUmessages_base@std@@"
.p2align 3
"type .?AV?$moneypunct@D$0A@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$moneypunct@D$0A@@std@@"
.p2align 3
"type .?AV?$_Mpunct@D@std@@": .quad type_info_table, 0
    .asciz ".?AV?$_Mpunct@D@std@@"
.p2align 3
"type .?AUmoney_base@std@@": .quad type_info_table, 0
    .asciz ".?AUmoney_base@std@@"
.p2align 3
"type .?AV?$moneypunct@D$00@std@@": .quad type_info_table, 0
    .asciz ".?AV?$moneypunct@D$00@std@@"
.p2align 3
"type .?AV?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
.p2align 3
"type .?AV?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
.p2align 3
"type .?AV?$basic_filebuf@_WU?$char_traits@_W@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_filebuf@_WU?$char_traits@_W@std@@@std@@"
.p2align 3
"type .?AV?$numpunct@_W@std@@": .quad type_info_table, 0
    .asciz ".?AV?$numpunct@_W@std@@"
.p2align 3
"type .?AV?$collate@_W@std@@": .quad type_info_table, 0
    .asciz ".?AV?$collate@_W@std@@"
.p2align 3
"type .?AV?$messages@_W@std@@": .quad type_info_table, 0
    .asciz ".?AV?$messages@_W@std@@"
.p2align 3
"type .?AV?$moneypunct@_W$0A@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$moneypunct@_W$0A@@std@@"
.p2align 3
"type .?AV?$_Mpunct@_W@std@@": .quad type_info_table, 0
    .asciz ".?AV?$_Mpunct@_W@std@@"
.p2align 3
"type .?AV?$moneypunct@_W$00@std@@": .quad type_info_table, 0
    .asciz ".?AV?$moneypunct@_W$00@std@@"
.p2align 3
"type .?AV?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
.p2align 3
"type .?AV?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
.p2align 3
"type .?AV?$basic_filebuf@GU?$char_traits@G@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$basic_filebuf@GU?$char_traits@G@std@@@std@@"
.p2align 3
"type .?AV?$numpunct@G@std@@": .quad type_info_table, 0
    .asciz ".?AV?$numpunct@G@std@@"
.p2align 3
"type .?AV?$collate@G@std@@": .quad type_info_table, 0
    .asciz ".?AV?$collate@G@std@@"
.p2align 3
"type .?AV?$messages@G@std@@": .quad type_info_table, 0
    .asciz ".?AV?$messages@G@std@@"
.p2align 3
"type .?AV?$moneypunct@G$0A@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$moneypunct@G$0A@@std@@"
.p2align 3
"type .?AV?$_Mpunct@G@std@@": .quad type_info_table, 0
    .asciz ".?AV?$_Mpunct@G@std@@"
.p2align 3
"type .?AV?$moneypunct@G$00@std@@": .quad type_info_table, 0
    .asciz ".?AV?$moneypunct@G$00@std@@"
.p2align 3
"type .?AV?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
.p2align 3
"type .?AV?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .quad type_info_table, 0
    .asciz ".?AV?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
.p2align 3
"type .?AVexception@std@@": .quad type_info_table, 0
    .asciz ".?AVexception@std@@"
.p2align 3
"type .?AVbad_alloc@std@@": .quad type_info_table, 0
    .asciz ".?AVbad_alloc@std@@"
.p2align 3
"type .?AVbad_exception@std@@": .quad type_info_table, 0
    .asciz ".?AVbad_exception@std@@"
.p2align 3
"type .?AVbad_cast@std@@": .quad type_info_table, 0
    .asciz ".?AVbad_cast@std@@"
.p2align 3
"type .?AVbad_function_call@std@@": .quad type_info_table, 0
    .asciz ".?AVbad_function_call@std@@"
.p2align 3
"type .?AVlogic_error@std@@": .quad type_info_table, 0
    .asciz ".?AVlogic_error@std@@"
.p2align 3
"type .?AVinvalid_argument@std@@": .quad type_info_table, 0
    .asciz ".?AVinvalid_argument@std@@"
.p2align 3
"type .?AVlength_error@std@@": .quad type_info_table, 0
    .asciz ".?AVlength_error@std@@"
.p2align 3
"type .?AVout_of_range@std@@": .quad type_info_table, 0
    .asciz ".?AVout_of_range@std@@"
.p2align 3
"type .?AVfuture_error@std@@": .quad type_info_table, 0
    .asciz ".?AVfuture_error@std@@"
.p2align 3
"type .?AVruntime_error@std@@": .quad type_info_table, 0
    .asciz ".?AVruntime_error@std@@"
.p2align 3
"type .?AVoverflow_error@std@@": .quad type_info_table, 0
    .asciz ".?AVoverflow_error@std@@"
.p2align 3
"type .?AVregex_error@std@@": .quad type_info_table, 0
    .asciz ".?AVregex_error@std@@"
.p2align 3
"type .?AV_System_error@std@@": .quad type_info_table, 0
    .asciz ".?AV_System_error@std@@"
.p2align 3
"type .?AVsystem_error@std@@": .quad type_info_table, 0
    .asciz ".?AVsystem_error@std@@"
.p2align 3
"type .?AVfailure@ios_base@std@@": .quad type_info_table, 0
    .asciz ".?AVfailure@ios_base@std@@"
.p2align 3
"type .?AV_Generic_error_category@std@@": .quad type_info_table, 0
    .asciz ".?AV_Generic_error_category@std@@"
.p2align 3
"type .?AVerror_category@std@@": .quad type_info_table, 0
    .asciz ".?AVerror_category@std@@"
.p2align 3
"type .?AV_Iostream_error_category2@std@@": .quad type_info_table, 0
    .asciz ".?AV_Iostream_error_category2@std@@"
.p2align 3
"type .?AV_System_error_category@std@@": .quad type_info_table, 0
    .asciz ".?AV_System_error_category@std@@"
.p2align 3
"type .?AV_Future_error_category2@std@@": .quad type_info_table, 0
    .asciz ".?AV_Future_error_category2@std@@"
.section .rdata,"dr"
.p2align 3
.globl type_info_table
type_info_table: .quad kept_nothing

# --- Hierarchies: the class and its bases, with where each one is ---

.p2align 2
"classes .?AV?$basic_streambuf@DU?$char_traits@D@std@@@std@@": .long 0, 0, 1
    .rva "bases .?AV?$basic_streambuf@DU?$char_traits@D@std@@@std@@"
"bases .?AV?$basic_streambuf@DU?$char_traits@D@std@@@std@@": .rva base_0
.p2align 2
"classes .?AV?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@": .long 0, 0, 1
    .rva "bases .?AV?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@"
"bases .?AV?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@": .rva base_1
.p2align 2
"classes .?AV?$basic_streambuf@GU?$char_traits@G@std@@@std@@": .long 0, 0, 1
    .rva "bases .?AV?$basic_streambuf@GU?$char_traits@G@std@@@std@@"
"bases .?AV?$basic_streambuf@GU?$char_traits@G@std@@@std@@": .rva base_2
.p2align 2
"classes .?AV?$basic_ios@DU?$char_traits@D@std@@@std@@": .long 0, 0, 3
    .rva "bases .?AV?$basic_ios@DU?$char_traits@D@std@@@std@@"
"bases .?AV?$basic_ios@DU?$char_traits@D@std@@@std@@": .rva base_3, base_4, base_5
.p2align 2
"classes .?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@": .long 0, 0, 3
    .rva "bases .?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@"
"bases .?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@": .rva base_6, base_4, base_5
.p2align 2
"classes .?AV?$basic_ios@GU?$char_traits@G@std@@@std@@": .long 0, 0, 3
    .rva "bases .?AV?$basic_ios@GU?$char_traits@G@std@@@std@@"
"bases .?AV?$basic_ios@GU?$char_traits@G@std@@@std@@": .rva base_7, base_4, base_5
.p2align 2
"classes .?AV?$basic_istream@DU?$char_traits@D@std@@@std@@": .long 0, 0, 4
    .rva "bases .?AV?$basic_istream@DU?$char_traits@D@std@@@std@@"
"bases .?AV?$basic_istream@DU?$char_traits@D@std@@@std@@": .rva base_8, base_9, base_10, base_11
.p2align 2
"classes .?AV?$basic_istream@_WU?$char_traits@_W@std@@@std@@": .long 0, 0, 4
    .rva "bases .?AV?$basic_istream@_WU?$char_traits@_W@std@@@std@@"
"bases .?AV?$basic_istream@_WU?$char_traits@_W@std@@@std@@": .rva base_12, base_13, base_10, base_11
.p2align 2
"classes .?AV?$basic_istream@GU?$char_traits@G@std@@@std@@": .long 0, 0, 4
    .rva "bases .?AV?$basic_istream@GU?$char_traits@G@std@@@std@@"
"bases .?AV?$basic_istream@GU?$char_traits@G@std@@@std@@": .rva base_14, base_15, base_10, base_11
.p2align 2
"classes .?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@": .long 0, 0, 4
    .rva "bases .?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@"
"bases .?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@": .rva base_16, base_9, base_10, base_11
.p2align 2
"classes .?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@": .long 0, 0, 4
    .rva "bases .?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@"
"bases .?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@": .rva base_17, base_13, base_10, base_11
.p2align 2
"classes .?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@": .long 0, 0, 4
    .rva "bases .?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@"
"bases .?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@": .rva base_18, base_15, base_10, base_11
.p2align 2
"classes .?AV?$basic_iostream@DU?$char_traits@D@std@@@std@@": .long 0, 3, 9
    .rva "bases .?AV?$basic_iostream@DU?$char_traits@D@std@@@std@@"
"bases .?AV?$basic_iostream@DU?$char_traits@D@std@@@std@@": .rva base_19, base_8, base_9, base_10, base_11, base_20, base_9, base_10, base_11
.p2align 2
"classes .?AV?$basic_iostream@_WU?$char_traits@_W@std@@@std@@": .long 0, 3, 9
    .rva "bases .?AV?$basic_iostream@_WU?$char_traits@_W@std@@@std@@"
"bases .?AV?$basic_iostream@_WU?$char_traits@_W@std@@@std@@": .rva base_21, base_12, base_13, base_10, base_11, base_22, base_13, base_10, base_11
.p2align 2
"classes .?AV?$basic_iostream@GU?$char_traits@G@std@@@std@@": .long 0, 3, 9
    .rva "bases .?AV?$basic_iostream@GU?$char_traits@G@std@@@std@@"
"bases .?AV?$basic_iostream@GU?$char_traits@G@std@@@std@@": .rva base_23, base_14, base_15, base_10, base_11, base_24, base_15, base_10, base_11
.p2align 2
"classes .?AV?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
"bases .?AV?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .rva base_25, base_26, base_27, base_28
.p2align 2
"classes .?AV?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
"bases .?AV?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .rva base_29, base_26, base_27, base_28
.p2align 2
"classes .?AV?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
"bases .?AV?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .rva base_30, base_26, base_27, base_28
.p2align 2
"classes .?AV?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
"bases .?AV?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .rva base_31, base_26, base_27, base_28
.p2align 2
"classes .?AV?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
"bases .?AV?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .rva base_32, base_26, base_27, base_28
.p2align 2
"classes .?AV?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
"bases .?AV?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .rva base_33, base_26, base_27, base_28
.p2align 2
"classes .?AV?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .long 0, 1, 5
    .rva "bases .?AV?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
"bases .?AV?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .rva base_34, base_35, base_26, base_27, base_28
.p2align 2
"classes .?AV?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .long 0, 1, 5
    .rva "bases .?AV?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
"bases .?AV?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .rva base_36, base_35, base_26, base_27, base_28
.p2align 2
"classes .?AV?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .long 0, 1, 5
    .rva "bases .?AV?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
"bases .?AV?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .rva base_37, base_35, base_26, base_27, base_28
.p2align 2
"classes .?AV?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
"bases .?AV?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .rva base_38, base_26, base_27, base_28
.p2align 2
"classes .?AV?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
"bases .?AV?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .rva base_39, base_26, base_27, base_28
.p2align 2
"classes .?AV?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
"bases .?AV?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .rva base_40, base_26, base_27, base_28
.p2align 2
"classes .?AV?$ctype@D@std@@": .long 0, 1, 5
    .rva "bases .?AV?$ctype@D@std@@"
"bases .?AV?$ctype@D@std@@": .rva base_41, base_42, base_26, base_27, base_28
.p2align 2
"classes .?AV?$ctype@_W@std@@": .long 0, 1, 5
    .rva "bases .?AV?$ctype@_W@std@@"
"bases .?AV?$ctype@_W@std@@": .rva base_43, base_42, base_26, base_27, base_28
.p2align 2
"classes .?AV?$ctype@G@std@@": .long 0, 1, 5
    .rva "bases .?AV?$ctype@G@std@@"
"bases .?AV?$ctype@G@std@@": .rva base_44, base_42, base_26, base_27, base_28
.p2align 2
"classes .?AV?$codecvt@_WDU_Mbstatet@@@std@@": .long 0, 1, 5
    .rva "bases .?AV?$codecvt@_WDU_Mbstatet@@@std@@"
"bases .?AV?$codecvt@_WDU_Mbstatet@@@std@@": .rva base_45, base_46, base_26, base_27, base_28
.p2align 2
"classes .?AV?$codecvt@GDU_Mbstatet@@@std@@": .long 0, 1, 5
    .rva "bases .?AV?$codecvt@GDU_Mbstatet@@@std@@"
"bases .?AV?$codecvt@GDU_Mbstatet@@@std@@": .rva base_47, base_46, base_26, base_27, base_28
.p2align 2
"classes .?AV?$codecvt@DDU_Mbstatet@@@std@@": .long 0, 1, 5
    .rva "bases .?AV?$codecvt@DDU_Mbstatet@@@std@@"
"bases .?AV?$codecvt@DDU_Mbstatet@@@std@@": .rva base_48, base_46, base_26, base_27, base_28
.p2align 2
"classes .?AV?$codecvt@_SDU_Mbstatet@@@std@@": .long 0, 1, 5
    .rva "bases .?AV?$codecvt@_SDU_Mbstatet@@@std@@"
"bases .?AV?$codecvt@_SDU_Mbstatet@@@std@@": .rva base_49, base_46, base_26, base_27, base_28
.p2align 2
"classes .?AV?$codecvt@_UDU_Mbstatet@@@std@@": .long 0, 1, 5
    .rva "bases .?AV?$codecvt@_UDU_Mbstatet@@@std@@"
"bases .?AV?$codecvt@_UDU_Mbstatet@@@std@@": .rva base_50, base_46, base_26, base_27, base_28
.p2align 2
"classes .?AVcodecvt_base@std@@": .long 0, 1, 4
    .rva "bases .?AVcodecvt_base@std@@"
"bases .?AVcodecvt_base@std@@": .rva base_46, base_26, base_27, base_28
.p2align 2
"classes .?AUctype_base@std@@": .long 0, 1, 4
    .rva "bases .?AUctype_base@std@@"
"bases .?AUctype_base@std@@": .rva base_42, base_26, base_27, base_28
.p2align 2
"classes .?AUtime_base@std@@": .long 0, 1, 4
    .rva "bases .?AUtime_base@std@@"
"bases .?AUtime_base@std@@": .rva base_35, base_26, base_27, base_28
.p2align 2
"classes .?AVfacet@locale@std@@": .long 0, 1, 3
    .rva "bases .?AVfacet@locale@std@@"
"bases .?AVfacet@locale@std@@": .rva base_26, base_27, base_28
.p2align 2
"classes .?AV_Locimp@locale@std@@": .long 0, 1, 4
    .rva "bases .?AV_Locimp@locale@std@@"
"bases .?AV_Locimp@locale@std@@": .rva base_51, base_26, base_27, base_28
.p2align 2
"classes .?AV_Facet_base@std@@": .long 0, 0, 1
    .rva "bases .?AV_Facet_base@std@@"
"bases .?AV_Facet_base@std@@": .rva base_27
.p2align 2
"classes .?AVios_base@std@@": .long 0, 0, 2
    .rva "bases .?AVios_base@std@@"
"bases .?AVios_base@std@@": .rva base_4, base_5
.p2align 2
"classes .?AV?$basic_filebuf@DU?$char_traits@D@std@@@std@@": .long 0, 0, 2
    .rva "bases .?AV?$basic_filebuf@DU?$char_traits@D@std@@@std@@"
"bases .?AV?$basic_filebuf@DU?$char_traits@D@std@@@std@@": .rva base_52, base_0
.p2align 2
"classes .?AV?$numpunct@D@std@@": .long 0, 1, 4
    .rva "bases .?AV?$numpunct@D@std@@"
"bases .?AV?$numpunct@D@std@@": .rva base_53, base_26, base_27, base_28
.p2align 2
"classes .?AV?$collate@D@std@@": .long 0, 1, 4
    .rva "bases .?AV?$collate@D@std@@"
"bases .?AV?$collate@D@std@@": .rva base_54, base_26, base_27, base_28
.p2align 2
"classes .?AV?$messages@D@std@@": .long 0, 1, 5
    .rva "bases .?AV?$messages@D@std@@"
"bases .?AV?$messages@D@std@@": .rva base_55, base_56, base_26, base_27, base_28
.p2align 2
"classes .?AV?$moneypunct@D$0A@@std@@": .long 0, 1, 6
    .rva "bases .?AV?$moneypunct@D$0A@@std@@"
"bases .?AV?$moneypunct@D$0A@@std@@": .rva base_57, base_58, base_59, base_26, base_27, base_28
.p2align 2
"classes .?AV?$moneypunct@D$00@std@@": .long 0, 1, 6
    .rva "bases .?AV?$moneypunct@D$00@std@@"
"bases .?AV?$moneypunct@D$00@std@@": .rva base_60, base_58, base_59, base_26, base_27, base_28
.p2align 2
"classes .?AV?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
"bases .?AV?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .rva base_61, base_26, base_27, base_28
.p2align 2
"classes .?AV?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
"bases .?AV?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@": .rva base_62, base_26, base_27, base_28
.p2align 2
"classes .?AV?$basic_filebuf@_WU?$char_traits@_W@std@@@std@@": .long 0, 0, 2
    .rva "bases .?AV?$basic_filebuf@_WU?$char_traits@_W@std@@@std@@"
"bases .?AV?$basic_filebuf@_WU?$char_traits@_W@std@@@std@@": .rva base_63, base_1
.p2align 2
"classes .?AV?$numpunct@_W@std@@": .long 0, 1, 4
    .rva "bases .?AV?$numpunct@_W@std@@"
"bases .?AV?$numpunct@_W@std@@": .rva base_64, base_26, base_27, base_28
.p2align 2
"classes .?AV?$collate@_W@std@@": .long 0, 1, 4
    .rva "bases .?AV?$collate@_W@std@@"
"bases .?AV?$collate@_W@std@@": .rva base_65, base_26, base_27, base_28
.p2align 2
"classes .?AV?$messages@_W@std@@": .long 0, 1, 5
    .rva "bases .?AV?$messages@_W@std@@"
"bases .?AV?$messages@_W@std@@": .rva base_66, base_56, base_26, base_27, base_28
.p2align 2
"classes .?AV?$moneypunct@_W$0A@@std@@": .long 0, 1, 6
    .rva "bases .?AV?$moneypunct@_W$0A@@std@@"
"bases .?AV?$moneypunct@_W$0A@@std@@": .rva base_67, base_68, base_59, base_26, base_27, base_28
.p2align 2
"classes .?AV?$moneypunct@_W$00@std@@": .long 0, 1, 6
    .rva "bases .?AV?$moneypunct@_W$00@std@@"
"bases .?AV?$moneypunct@_W$00@std@@": .rva base_69, base_68, base_59, base_26, base_27, base_28
.p2align 2
"classes .?AV?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
"bases .?AV?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .rva base_70, base_26, base_27, base_28
.p2align 2
"classes .?AV?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
"bases .?AV?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@": .rva base_71, base_26, base_27, base_28
.p2align 2
"classes .?AV?$basic_filebuf@GU?$char_traits@G@std@@@std@@": .long 0, 0, 2
    .rva "bases .?AV?$basic_filebuf@GU?$char_traits@G@std@@@std@@"
"bases .?AV?$basic_filebuf@GU?$char_traits@G@std@@@std@@": .rva base_72, base_2
.p2align 2
"classes .?AV?$numpunct@G@std@@": .long 0, 1, 4
    .rva "bases .?AV?$numpunct@G@std@@"
"bases .?AV?$numpunct@G@std@@": .rva base_73, base_26, base_27, base_28
.p2align 2
"classes .?AV?$collate@G@std@@": .long 0, 1, 4
    .rva "bases .?AV?$collate@G@std@@"
"bases .?AV?$collate@G@std@@": .rva base_74, base_26, base_27, base_28
.p2align 2
"classes .?AV?$messages@G@std@@": .long 0, 1, 5
    .rva "bases .?AV?$messages@G@std@@"
"bases .?AV?$messages@G@std@@": .rva base_75, base_56, base_26, base_27, base_28
.p2align 2
"classes .?AV?$moneypunct@G$0A@@std@@": .long 0, 1, 6
    .rva "bases .?AV?$moneypunct@G$0A@@std@@"
"bases .?AV?$moneypunct@G$0A@@std@@": .rva base_76, base_77, base_59, base_26, base_27, base_28
.p2align 2
"classes .?AV?$moneypunct@G$00@std@@": .long 0, 1, 6
    .rva "bases .?AV?$moneypunct@G$00@std@@"
"bases .?AV?$moneypunct@G$00@std@@": .rva base_78, base_77, base_59, base_26, base_27, base_28
.p2align 2
"classes .?AV?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
"bases .?AV?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .rva base_79, base_26, base_27, base_28
.p2align 2
"classes .?AV?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .long 0, 1, 4
    .rva "bases .?AV?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
"bases .?AV?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@": .rva base_80, base_26, base_27, base_28
.p2align 2
"classes .?AVexception@std@@": .long 0, 0, 1
    .rva "bases .?AVexception@std@@"
"bases .?AVexception@std@@": .rva base_81
.p2align 2
"classes .?AVbad_alloc@std@@": .long 0, 0, 2
    .rva "bases .?AVbad_alloc@std@@"
"bases .?AVbad_alloc@std@@": .rva base_82, base_81
.p2align 2
"classes .?AVbad_exception@std@@": .long 0, 0, 2
    .rva "bases .?AVbad_exception@std@@"
"bases .?AVbad_exception@std@@": .rva base_83, base_81
.p2align 2
"classes .?AVbad_cast@std@@": .long 0, 0, 2
    .rva "bases .?AVbad_cast@std@@"
"bases .?AVbad_cast@std@@": .rva base_84, base_81
.p2align 2
"classes .?AVbad_function_call@std@@": .long 0, 0, 2
    .rva "bases .?AVbad_function_call@std@@"
"bases .?AVbad_function_call@std@@": .rva base_85, base_81
.p2align 2
"classes .?AVlogic_error@std@@": .long 0, 0, 2
    .rva "bases .?AVlogic_error@std@@"
"bases .?AVlogic_error@std@@": .rva base_86, base_81
.p2align 2
"classes .?AVinvalid_argument@std@@": .long 0, 0, 3
    .rva "bases .?AVinvalid_argument@std@@"
"bases .?AVinvalid_argument@std@@": .rva base_87, base_86, base_81
.p2align 2
"classes .?AVlength_error@std@@": .long 0, 0, 3
    .rva "bases .?AVlength_error@std@@"
"bases .?AVlength_error@std@@": .rva base_88, base_86, base_81
.p2align 2
"classes .?AVout_of_range@std@@": .long 0, 0, 3
    .rva "bases .?AVout_of_range@std@@"
"bases .?AVout_of_range@std@@": .rva base_89, base_86, base_81
.p2align 2
"classes .?AVfuture_error@std@@": .long 0, 0, 3
    .rva "bases .?AVfuture_error@std@@"
"bases .?AVfuture_error@std@@": .rva base_90, base_86, base_81
.p2align 2
"classes .?AVruntime_error@std@@": .long 0, 0, 2
    .rva "bases .?AVruntime_error@std@@"
"bases .?AVruntime_error@std@@": .rva base_91, base_81
.p2align 2
"classes .?AVoverflow_error@std@@": .long 0, 0, 3
    .rva "bases .?AVoverflow_error@std@@"
"bases .?AVoverflow_error@std@@": .rva base_92, base_91, base_81
.p2align 2
"classes .?AVregex_error@std@@": .long 0, 0, 3
    .rva "bases .?AVregex_error@std@@"
"bases .?AVregex_error@std@@": .rva base_93, base_91, base_81
.p2align 2
"classes .?AV_System_error@std@@": .long 0, 0, 3
    .rva "bases .?AV_System_error@std@@"
"bases .?AV_System_error@std@@": .rva base_94, base_91, base_81
.p2align 2
"classes .?AVsystem_error@std@@": .long 0, 0, 4
    .rva "bases .?AVsystem_error@std@@"
"bases .?AVsystem_error@std@@": .rva base_95, base_94, base_91, base_81
.p2align 2
"classes .?AVfailure@ios_base@std@@": .long 0, 0, 5
    .rva "bases .?AVfailure@ios_base@std@@"
"bases .?AVfailure@ios_base@std@@": .rva base_96, base_95, base_94, base_91, base_81
.p2align 2
"classes .?AV_Generic_error_category@std@@": .long 0, 0, 2
    .rva "bases .?AV_Generic_error_category@std@@"
"bases .?AV_Generic_error_category@std@@": .rva base_97, base_98
.p2align 2
"classes .?AV_Iostream_error_category2@std@@": .long 0, 0, 2
    .rva "bases .?AV_Iostream_error_category2@std@@"
"bases .?AV_Iostream_error_category2@std@@": .rva base_99, base_98
.p2align 2
"classes .?AV_System_error_category@std@@": .long 0, 0, 2
    .rva "bases .?AV_System_error_category@std@@"
"bases .?AV_System_error_category@std@@": .rva base_100, base_98
.p2align 2
"classes .?AV_Future_error_category2@std@@": .long 0, 0, 2
    .rva "bases .?AV_Future_error_category2@std@@"
"bases .?AV_Future_error_category2@std@@": .rva base_101, base_98
.p2align 2
"classes .?AV?$_Iosb@H@std@@": .long 0, 0, 1
    .rva "bases .?AV?$_Iosb@H@std@@"
"bases .?AV?$_Iosb@H@std@@": .rva base_102
.p2align 2
"classes .?AU_Crt_new_delete@std@@": .long 0, 0, 1
    .rva "bases .?AU_Crt_new_delete@std@@"
"bases .?AU_Crt_new_delete@std@@": .rva base_103
.p2align 2
"classes .?AUmessages_base@std@@": .long 0, 1, 4
    .rva "bases .?AUmessages_base@std@@"
"bases .?AUmessages_base@std@@": .rva base_56, base_26, base_27, base_28
.p2align 2
"classes .?AV?$_Mpunct@D@std@@": .long 0, 1, 5
    .rva "bases .?AV?$_Mpunct@D@std@@"
"bases .?AV?$_Mpunct@D@std@@": .rva base_58, base_59, base_26, base_27, base_28
.p2align 2
"classes .?AUmoney_base@std@@": .long 0, 1, 4
    .rva "bases .?AUmoney_base@std@@"
"bases .?AUmoney_base@std@@": .rva base_59, base_26, base_27, base_28
.p2align 2
"classes .?AV?$_Mpunct@_W@std@@": .long 0, 1, 5
    .rva "bases .?AV?$_Mpunct@_W@std@@"
"bases .?AV?$_Mpunct@_W@std@@": .rva base_68, base_59, base_26, base_27, base_28
.p2align 2
"classes .?AV?$_Mpunct@G@std@@": .long 0, 1, 5
    .rva "bases .?AV?$_Mpunct@G@std@@"
"bases .?AV?$_Mpunct@G@std@@": .rva base_77, base_59, base_26, base_27, base_28
.p2align 2
"classes .?AVerror_category@std@@": .long 0, 0, 1
    .rva "bases .?AVerror_category@std@@"
"bases .?AVerror_category@std@@": .rva base_98
base_0: .rva "type .?AV?$basic_streambuf@DU?$char_traits@D@std@@@std@@"
    .long 0, 0, -1, 0, 64
    .rva "classes .?AV?$basic_streambuf@DU?$char_traits@D@std@@@std@@"
base_1: .rva "type .?AV?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@"
    .long 0, 0, -1, 0, 64
    .rva "classes .?AV?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@"
base_2: .rva "type .?AV?$basic_streambuf@GU?$char_traits@G@std@@@std@@"
    .long 0, 0, -1, 0, 64
    .rva "classes .?AV?$basic_streambuf@GU?$char_traits@G@std@@@std@@"
base_3: .rva "type .?AV?$basic_ios@DU?$char_traits@D@std@@@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AV?$basic_ios@DU?$char_traits@D@std@@@std@@"
base_4: .rva "type .?AVios_base@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AVios_base@std@@"
base_5: .rva "type .?AV?$_Iosb@H@std@@"
    .long 0, 8, -1, 0, 64
    .rva "classes .?AV?$_Iosb@H@std@@"
base_6: .rva "type .?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@"
base_7: .rva "type .?AV?$basic_ios@GU?$char_traits@G@std@@@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AV?$basic_ios@GU?$char_traits@G@std@@@std@@"
base_8: .rva "type .?AV?$basic_istream@DU?$char_traits@D@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$basic_istream@DU?$char_traits@D@std@@@std@@"
base_9: .rva "type .?AV?$basic_ios@DU?$char_traits@D@std@@@std@@"
    .long 2, 0, 0, 4, 80
    .rva "classes .?AV?$basic_ios@DU?$char_traits@D@std@@@std@@"
base_10: .rva "type .?AVios_base@std@@"
    .long 1, 0, 0, 4, 64
    .rva "classes .?AVios_base@std@@"
base_11: .rva "type .?AV?$_Iosb@H@std@@"
    .long 0, 8, 0, 4, 64
    .rva "classes .?AV?$_Iosb@H@std@@"
base_12: .rva "type .?AV?$basic_istream@_WU?$char_traits@_W@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$basic_istream@_WU?$char_traits@_W@std@@@std@@"
base_13: .rva "type .?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@"
    .long 2, 0, 0, 4, 80
    .rva "classes .?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@"
base_14: .rva "type .?AV?$basic_istream@GU?$char_traits@G@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$basic_istream@GU?$char_traits@G@std@@@std@@"
base_15: .rva "type .?AV?$basic_ios@GU?$char_traits@G@std@@@std@@"
    .long 2, 0, 0, 4, 80
    .rva "classes .?AV?$basic_ios@GU?$char_traits@G@std@@@std@@"
base_16: .rva "type .?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@"
base_17: .rva "type .?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@"
base_18: .rva "type .?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@"
base_19: .rva "type .?AV?$basic_iostream@DU?$char_traits@D@std@@@std@@"
    .long 8, 0, -1, 0, 64
    .rva "classes .?AV?$basic_iostream@DU?$char_traits@D@std@@@std@@"
base_20: .rva "type .?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@"
    .long 3, 16, -1, 0, 64
    .rva "classes .?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@"
base_21: .rva "type .?AV?$basic_iostream@_WU?$char_traits@_W@std@@@std@@"
    .long 8, 0, -1, 0, 64
    .rva "classes .?AV?$basic_iostream@_WU?$char_traits@_W@std@@@std@@"
base_22: .rva "type .?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@"
    .long 3, 16, -1, 0, 64
    .rva "classes .?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@"
base_23: .rva "type .?AV?$basic_iostream@GU?$char_traits@G@std@@@std@@"
    .long 8, 0, -1, 0, 64
    .rva "classes .?AV?$basic_iostream@GU?$char_traits@G@std@@@std@@"
base_24: .rva "type .?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@"
    .long 3, 16, -1, 0, 64
    .rva "classes .?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@"
base_25: .rva "type .?AV?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
base_26: .rva "type .?AVfacet@locale@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AVfacet@locale@std@@"
base_27: .rva "type .?AV_Facet_base@std@@"
    .long 0, 0, -1, 0, 64
    .rva "classes .?AV_Facet_base@std@@"
base_28: .rva "type .?AU_Crt_new_delete@std@@"
    .long 0, 8, -1, 0, 64
    .rva "classes .?AU_Crt_new_delete@std@@"
base_29: .rva "type .?AV?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
base_30: .rva "type .?AV?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
base_31: .rva "type .?AV?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
base_32: .rva "type .?AV?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
base_33: .rva "type .?AV?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
base_34: .rva "type .?AV?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
base_35: .rva "type .?AUtime_base@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AUtime_base@std@@"
base_36: .rva "type .?AV?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
base_37: .rva "type .?AV?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
base_38: .rva "type .?AV?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
base_39: .rva "type .?AV?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
base_40: .rva "type .?AV?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
base_41: .rva "type .?AV?$ctype@D@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$ctype@D@std@@"
base_42: .rva "type .?AUctype_base@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AUctype_base@std@@"
base_43: .rva "type .?AV?$ctype@_W@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$ctype@_W@std@@"
base_44: .rva "type .?AV?$ctype@G@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$ctype@G@std@@"
base_45: .rva "type .?AV?$codecvt@_WDU_Mbstatet@@@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$codecvt@_WDU_Mbstatet@@@std@@"
base_46: .rva "type .?AVcodecvt_base@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AVcodecvt_base@std@@"
base_47: .rva "type .?AV?$codecvt@GDU_Mbstatet@@@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$codecvt@GDU_Mbstatet@@@std@@"
base_48: .rva "type .?AV?$codecvt@DDU_Mbstatet@@@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$codecvt@DDU_Mbstatet@@@std@@"
base_49: .rva "type .?AV?$codecvt@_SDU_Mbstatet@@@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$codecvt@_SDU_Mbstatet@@@std@@"
base_50: .rva "type .?AV?$codecvt@_UDU_Mbstatet@@@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$codecvt@_UDU_Mbstatet@@@std@@"
base_51: .rva "type .?AV_Locimp@locale@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV_Locimp@locale@std@@"
base_52: .rva "type .?AV?$basic_filebuf@DU?$char_traits@D@std@@@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AV?$basic_filebuf@DU?$char_traits@D@std@@@std@@"
base_53: .rva "type .?AV?$numpunct@D@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$numpunct@D@std@@"
base_54: .rva "type .?AV?$collate@D@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$collate@D@std@@"
base_55: .rva "type .?AV?$messages@D@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$messages@D@std@@"
base_56: .rva "type .?AUmessages_base@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AUmessages_base@std@@"
base_57: .rva "type .?AV?$moneypunct@D$0A@@std@@"
    .long 5, 0, -1, 0, 64
    .rva "classes .?AV?$moneypunct@D$0A@@std@@"
base_58: .rva "type .?AV?$_Mpunct@D@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$_Mpunct@D@std@@"
base_59: .rva "type .?AUmoney_base@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AUmoney_base@std@@"
base_60: .rva "type .?AV?$moneypunct@D$00@std@@"
    .long 5, 0, -1, 0, 64
    .rva "classes .?AV?$moneypunct@D$00@std@@"
base_61: .rva "type .?AV?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
base_62: .rva "type .?AV?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@"
base_63: .rva "type .?AV?$basic_filebuf@_WU?$char_traits@_W@std@@@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AV?$basic_filebuf@_WU?$char_traits@_W@std@@@std@@"
base_64: .rva "type .?AV?$numpunct@_W@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$numpunct@_W@std@@"
base_65: .rva "type .?AV?$collate@_W@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$collate@_W@std@@"
base_66: .rva "type .?AV?$messages@_W@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$messages@_W@std@@"
base_67: .rva "type .?AV?$moneypunct@_W$0A@@std@@"
    .long 5, 0, -1, 0, 64
    .rva "classes .?AV?$moneypunct@_W$0A@@std@@"
base_68: .rva "type .?AV?$_Mpunct@_W@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$_Mpunct@_W@std@@"
base_69: .rva "type .?AV?$moneypunct@_W$00@std@@"
    .long 5, 0, -1, 0, 64
    .rva "classes .?AV?$moneypunct@_W$00@std@@"
base_70: .rva "type .?AV?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
base_71: .rva "type .?AV?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@"
base_72: .rva "type .?AV?$basic_filebuf@GU?$char_traits@G@std@@@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AV?$basic_filebuf@GU?$char_traits@G@std@@@std@@"
base_73: .rva "type .?AV?$numpunct@G@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$numpunct@G@std@@"
base_74: .rva "type .?AV?$collate@G@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$collate@G@std@@"
base_75: .rva "type .?AV?$messages@G@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$messages@G@std@@"
base_76: .rva "type .?AV?$moneypunct@G$0A@@std@@"
    .long 5, 0, -1, 0, 64
    .rva "classes .?AV?$moneypunct@G$0A@@std@@"
base_77: .rva "type .?AV?$_Mpunct@G@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AV?$_Mpunct@G@std@@"
base_78: .rva "type .?AV?$moneypunct@G$00@std@@"
    .long 5, 0, -1, 0, 64
    .rva "classes .?AV?$moneypunct@G$00@std@@"
base_79: .rva "type .?AV?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
base_80: .rva "type .?AV?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AV?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@"
base_81: .rva "type .?AVexception@std@@"
    .long 0, 0, -1, 0, 64
    .rva "classes .?AVexception@std@@"
base_82: .rva "type .?AVbad_alloc@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AVbad_alloc@std@@"
base_83: .rva "type .?AVbad_exception@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AVbad_exception@std@@"
base_84: .rva "type .?AVbad_cast@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AVbad_cast@std@@"
base_85: .rva "type .?AVbad_function_call@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AVbad_function_call@std@@"
base_86: .rva "type .?AVlogic_error@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AVlogic_error@std@@"
base_87: .rva "type .?AVinvalid_argument@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AVinvalid_argument@std@@"
base_88: .rva "type .?AVlength_error@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AVlength_error@std@@"
base_89: .rva "type .?AVout_of_range@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AVout_of_range@std@@"
base_90: .rva "type .?AVfuture_error@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AVfuture_error@std@@"
base_91: .rva "type .?AVruntime_error@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AVruntime_error@std@@"
base_92: .rva "type .?AVoverflow_error@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AVoverflow_error@std@@"
base_93: .rva "type .?AVregex_error@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AVregex_error@std@@"
base_94: .rva "type .?AV_System_error@std@@"
    .long 2, 0, -1, 0, 64
    .rva "classes .?AV_System_error@std@@"
base_95: .rva "type .?AVsystem_error@std@@"
    .long 3, 0, -1, 0, 64
    .rva "classes .?AVsystem_error@std@@"
base_96: .rva "type .?AVfailure@ios_base@std@@"
    .long 4, 0, -1, 0, 64
    .rva "classes .?AVfailure@ios_base@std@@"
base_97: .rva "type .?AV_Generic_error_category@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AV_Generic_error_category@std@@"
base_98: .rva "type .?AVerror_category@std@@"
    .long 0, 0, -1, 0, 64
    .rva "classes .?AVerror_category@std@@"
base_99: .rva "type .?AV_Iostream_error_category2@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AV_Iostream_error_category2@std@@"
base_100: .rva "type .?AV_System_error_category@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AV_System_error_category@std@@"
base_101: .rva "type .?AV_Future_error_category2@std@@"
    .long 1, 0, -1, 0, 64
    .rva "classes .?AV_Future_error_category2@std@@"
base_102: .rva "type .?AV?$_Iosb@H@std@@"
    .long 0, 0, -1, 0, 64
    .rva "classes .?AV?$_Iosb@H@std@@"
base_103: .rva "type .?AU_Crt_new_delete@std@@"
    .long 0, 0, -1, 0, 64
    .rva "classes .?AU_Crt_new_delete@std@@"

# --- Virtual functions ---

.p2align 3
described_vt_sbuf_c: .long 1, 0, 0
    .rva "type .?AV?$basic_streambuf@DU?$char_traits@D@std@@@std@@", "classes .?AV?$basic_streambuf@DU?$char_traits@D@std@@@std@@", described_vt_sbuf_c
    .quad described_vt_sbuf_c
"??_7?$basic_streambuf@DU?$char_traits@D@std@@@std@@6B@":
"vt_sbuf_c":
    .quad "@sbuf<c>::delete"
    .quad "?_Lock@?$basic_streambuf@DU?$char_traits@D@std@@@std@@UEAAXXZ"
    .quad "?_Unlock@?$basic_streambuf@DU?$char_traits@D@std@@@std@@UEAAXXZ"
    .quad "?overflow@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHH@Z"
    .quad "?pbackfail@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHH@Z"
    .quad "?showmanyc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA_JXZ"
    .quad "?underflow@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHXZ"
    .quad "?uflow@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHXZ"
    .quad "?xsgetn@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA_JPEAD_J@Z"
    .quad "?xsputn@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA_JPEBD_J@Z"
    .quad "?seekoff@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA?AV?$fpos@U_Mbstatet@@@2@_JHH@Z"
    .quad "?seekpos@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA?AV?$fpos@U_Mbstatet@@@2@V32@H@Z"
    .quad "?setbuf@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAPEAV12@PEAD_J@Z"
    .quad "?sync@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAHXZ"
    .quad "?imbue@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAAXAEBVlocale@2@@Z"

.p2align 3
described_vt_sbuf_w: .long 1, 0, 0
    .rva "type .?AV?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@", "classes .?AV?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@", described_vt_sbuf_w
    .quad described_vt_sbuf_w
"??_7?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@6B@":
"vt_sbuf_w":
    .quad "@sbuf<w>::delete"
    .quad "?_Lock@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@UEAAXXZ"
    .quad "?_Unlock@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@UEAAXXZ"
    .quad "?overflow@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAGG@Z"
    .quad "?pbackfail@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAGG@Z"
    .quad "?showmanyc@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAA_JXZ"
    .quad "?underflow@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAGXZ"
    .quad "?uflow@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAGXZ"
    .quad "?xsgetn@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAA_JPEA_W_J@Z"
    .quad "?xsputn@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAA_JPEB_W_J@Z"
    .quad "?seekoff@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAA?AV?$fpos@U_Mbstatet@@@2@_JHH@Z"
    .quad "?seekpos@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAA?AV?$fpos@U_Mbstatet@@@2@V32@H@Z"
    .quad "?setbuf@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAPEAV12@PEA_W_J@Z"
    .quad "?sync@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAHXZ"
    .quad "?imbue@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAAXAEBVlocale@2@@Z"

.p2align 3
described_vt_sbuf_g: .long 1, 0, 0
    .rva "type .?AV?$basic_streambuf@GU?$char_traits@G@std@@@std@@", "classes .?AV?$basic_streambuf@GU?$char_traits@G@std@@@std@@", described_vt_sbuf_g
    .quad described_vt_sbuf_g
"??_7?$basic_streambuf@GU?$char_traits@G@std@@@std@@6B@":
"vt_sbuf_g":
    .quad "@sbuf<g>::delete"
    .quad "?_Lock@?$basic_streambuf@GU?$char_traits@G@std@@@std@@UEAAXXZ"
    .quad "?_Unlock@?$basic_streambuf@GU?$char_traits@G@std@@@std@@UEAAXXZ"
    .quad "?overflow@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAAGG@Z"
    .quad "?pbackfail@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAAGG@Z"
    .quad "?showmanyc@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAA_JXZ"
    .quad "?underflow@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAAGXZ"
    .quad "?uflow@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAAGXZ"
    .quad "?xsgetn@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAA_JPEAG_J@Z"
    .quad "?xsputn@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAA_JPEBG_J@Z"
    .quad "?seekoff@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAA?AV?$fpos@U_Mbstatet@@@2@_JHH@Z"
    .quad "?seekpos@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAA?AV?$fpos@U_Mbstatet@@@2@V32@H@Z"
    .quad "?setbuf@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAAPEAV12@PEAG_J@Z"
    .quad "?sync@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAAHXZ"
    .quad "?imbue@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAAXAEBVlocale@2@@Z"

.p2align 3
described_vt_ios_c: .long 1, 0, 0
    .rva "type .?AV?$basic_ios@DU?$char_traits@D@std@@@std@@", "classes .?AV?$basic_ios@DU?$char_traits@D@std@@@std@@", described_vt_ios_c
    .quad described_vt_ios_c
"??_7?$basic_ios@DU?$char_traits@D@std@@@std@@6B@":
"vt_ios_c":
    .quad "@ios<c>::delete"

.p2align 3
described_vt_ios_w: .long 1, 0, 0
    .rva "type .?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@", "classes .?AV?$basic_ios@_WU?$char_traits@_W@std@@@std@@", described_vt_ios_w
    .quad described_vt_ios_w
"??_7?$basic_ios@_WU?$char_traits@_W@std@@@std@@6B@":
"vt_ios_w":
    .quad "@ios<w>::delete"

.p2align 3
described_vt_ios_g: .long 1, 0, 0
    .rva "type .?AV?$basic_ios@GU?$char_traits@G@std@@@std@@", "classes .?AV?$basic_ios@GU?$char_traits@G@std@@@std@@", described_vt_ios_g
    .quad described_vt_ios_g
"??_7?$basic_ios@GU?$char_traits@G@std@@@std@@6B@":
"vt_ios_g":
    .quad "@ios<g>::delete"

.p2align 3
described_vt_istream_c: .long 1, 24, 4
    .rva "type .?AV?$basic_istream@DU?$char_traits@D@std@@@std@@", "classes .?AV?$basic_istream@DU?$char_traits@D@std@@@std@@", described_vt_istream_c
    .quad described_vt_istream_c
"??_7?$basic_istream@DU?$char_traits@D@std@@@std@@6B@":
"vt_istream_c":
    .quad "@istream<c>::delete"

.p2align 3
described_vt_istream_w: .long 1, 24, 4
    .rva "type .?AV?$basic_istream@_WU?$char_traits@_W@std@@@std@@", "classes .?AV?$basic_istream@_WU?$char_traits@_W@std@@@std@@", described_vt_istream_w
    .quad described_vt_istream_w
"??_7?$basic_istream@_WU?$char_traits@_W@std@@@std@@6B@":
"vt_istream_w":
    .quad "@istream<w>::delete"

.p2align 3
described_vt_istream_g: .long 1, 24, 4
    .rva "type .?AV?$basic_istream@GU?$char_traits@G@std@@@std@@", "classes .?AV?$basic_istream@GU?$char_traits@G@std@@@std@@", described_vt_istream_g
    .quad described_vt_istream_g
"??_7?$basic_istream@GU?$char_traits@G@std@@@std@@6B@":
"vt_istream_g":
    .quad "@istream<g>::delete"

.p2align 3
described_vt_ostream_c: .long 1, 16, 4
    .rva "type .?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@", "classes .?AV?$basic_ostream@DU?$char_traits@D@std@@@std@@", described_vt_ostream_c
    .quad described_vt_ostream_c
"??_7?$basic_ostream@DU?$char_traits@D@std@@@std@@6B@":
"vt_ostream_c":
    .quad "@ostream<c>::delete"

.p2align 3
described_vt_ostream_w: .long 1, 16, 4
    .rva "type .?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@", "classes .?AV?$basic_ostream@_WU?$char_traits@_W@std@@@std@@", described_vt_ostream_w
    .quad described_vt_ostream_w
"??_7?$basic_ostream@_WU?$char_traits@_W@std@@@std@@6B@":
"vt_ostream_w":
    .quad "@ostream<w>::delete"

.p2align 3
described_vt_ostream_g: .long 1, 16, 4
    .rva "type .?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@", "classes .?AV?$basic_ostream@GU?$char_traits@G@std@@@std@@", described_vt_ostream_g
    .quad described_vt_ostream_g
"??_7?$basic_ostream@GU?$char_traits@G@std@@@std@@6B@":
"vt_ostream_g":
    .quad "@ostream<g>::delete"

.p2align 3
described_vt_iostream_c: .long 1, 32, 4
    .rva "type .?AV?$basic_iostream@DU?$char_traits@D@std@@@std@@", "classes .?AV?$basic_iostream@DU?$char_traits@D@std@@@std@@", described_vt_iostream_c
    .quad described_vt_iostream_c
"??_7?$basic_iostream@DU?$char_traits@D@std@@@std@@6B@":
"vt_iostream_c":
    .quad "@iostream<c>::delete"

.p2align 3
described_vt_iostream_w: .long 1, 32, 4
    .rva "type .?AV?$basic_iostream@_WU?$char_traits@_W@std@@@std@@", "classes .?AV?$basic_iostream@_WU?$char_traits@_W@std@@@std@@", described_vt_iostream_w
    .quad described_vt_iostream_w
"??_7?$basic_iostream@_WU?$char_traits@_W@std@@@std@@6B@":
"vt_iostream_w":
    .quad "@iostream<w>::delete"

.p2align 3
described_vt_iostream_g: .long 1, 32, 4
    .rva "type .?AV?$basic_iostream@GU?$char_traits@G@std@@@std@@", "classes .?AV?$basic_iostream@GU?$char_traits@G@std@@@std@@", described_vt_iostream_g
    .quad described_vt_iostream_g
"??_7?$basic_iostream@GU?$char_traits@G@std@@@std@@6B@":
"vt_iostream_g":
    .quad "@iostream<g>::delete"

.p2align 3
described_vt_num_get_c: .long 1, 0, 0
    .rva "type .?AV?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", "classes .?AV?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", described_vt_num_get_c
    .quad described_vt_num_get_c
"??_7?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@":
"vt_num_get_c":
    .quad "@num_get<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEAPEAX@Z"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEAO@Z"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEAN@Z"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEAM@Z"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEA_K@Z"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEA_J@Z"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEAK@Z"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEAJ@Z"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEAI@Z"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEAG@Z"
    .quad "?do_get@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHAEA_N@Z"

.p2align 3
described_vt_num_get_w: .long 1, 0, 0
    .rva "type .?AV?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", "classes .?AV?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", described_vt_num_get_w
    .quad described_vt_num_get_w
"??_7?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@":
"vt_num_get_w":
    .quad "@num_get<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEAPEAX@Z"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEAO@Z"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEAN@Z"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEAM@Z"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEA_K@Z"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEA_J@Z"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEAK@Z"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEAJ@Z"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEAI@Z"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEAG@Z"
    .quad "?do_get@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHAEA_N@Z"

.p2align 3
described_vt_num_get_g: .long 1, 0, 0
    .rva "type .?AV?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", "classes .?AV?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", described_vt_num_get_g
    .quad described_vt_num_get_g
"??_7?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@":
"vt_num_get_g":
    .quad "@num_get<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEAPEAX@Z"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEAO@Z"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEAN@Z"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEAM@Z"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEA_K@Z"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEA_J@Z"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEAK@Z"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEAJ@Z"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEAI@Z"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEAG@Z"
    .quad "?do_get@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHAEA_N@Z"

.p2align 3
described_vt_num_put_c: .long 1, 0, 0
    .rva "type .?AV?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", "classes .?AV?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", described_vt_num_put_c
    .quad described_vt_num_put_c
"??_7?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@":
"vt_num_put_c":
    .quad "@num_put<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_put@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@DU?$char_traits@D@std@@@2@V32@AEAVios_base@2@DPEBX@Z"
    .quad "?do_put@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@DU?$char_traits@D@std@@@2@V32@AEAVios_base@2@DO@Z"
    .quad "?do_put@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@DU?$char_traits@D@std@@@2@V32@AEAVios_base@2@DN@Z"
    .quad "?do_put@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@DU?$char_traits@D@std@@@2@V32@AEAVios_base@2@D_K@Z"
    .quad "?do_put@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@DU?$char_traits@D@std@@@2@V32@AEAVios_base@2@D_J@Z"
    .quad "?do_put@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@DU?$char_traits@D@std@@@2@V32@AEAVios_base@2@DK@Z"
    .quad "?do_put@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@DU?$char_traits@D@std@@@2@V32@AEAVios_base@2@DJ@Z"
    .quad "?do_put@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@DU?$char_traits@D@std@@@2@V32@AEAVios_base@2@D_N@Z"

.p2align 3
described_vt_num_put_w: .long 1, 0, 0
    .rva "type .?AV?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", "classes .?AV?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", described_vt_num_put_w
    .quad described_vt_num_put_w
"??_7?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@":
"vt_num_put_w":
    .quad "@num_put<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_put@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@AEAVios_base@2@_WPEBX@Z"
    .quad "?do_put@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@AEAVios_base@2@_WO@Z"
    .quad "?do_put@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@AEAVios_base@2@_WN@Z"
    .quad "?do_put@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@AEAVios_base@2@_W_K@Z"
    .quad "?do_put@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@AEAVios_base@2@_W_J@Z"
    .quad "?do_put@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@AEAVios_base@2@_WK@Z"
    .quad "?do_put@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@AEAVios_base@2@_WJ@Z"
    .quad "?do_put@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@AEAVios_base@2@_W_N@Z"

.p2align 3
described_vt_num_put_g: .long 1, 0, 0
    .rva "type .?AV?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", "classes .?AV?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", described_vt_num_put_g
    .quad described_vt_num_put_g
"??_7?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@":
"vt_num_put_g":
    .quad "@num_put<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_put@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@GU?$char_traits@G@std@@@2@V32@AEAVios_base@2@GPEBX@Z"
    .quad "?do_put@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@GU?$char_traits@G@std@@@2@V32@AEAVios_base@2@GO@Z"
    .quad "?do_put@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@GU?$char_traits@G@std@@@2@V32@AEAVios_base@2@GN@Z"
    .quad "?do_put@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@GU?$char_traits@G@std@@@2@V32@AEAVios_base@2@G_K@Z"
    .quad "?do_put@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@GU?$char_traits@G@std@@@2@V32@AEAVios_base@2@G_J@Z"
    .quad "?do_put@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@GU?$char_traits@G@std@@@2@V32@AEAVios_base@2@GK@Z"
    .quad "?do_put@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@GU?$char_traits@G@std@@@2@V32@AEAVios_base@2@GJ@Z"
    .quad "?do_put@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@GU?$char_traits@G@std@@@2@V32@AEAVios_base@2@G_N@Z"

.p2align 3
described_vt_time_get_c: .long 1, 0, 0
    .rva "type .?AV?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", "classes .?AV?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", described_vt_time_get_c
    .quad described_vt_time_get_c
"??_7?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@":
"vt_time_get_c":
    .quad "@time_get<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_date_order@?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AW4dateorder@time_base@2@XZ"
    .quad "?do_get_time@?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_date@?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_weekday@?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_monthname@?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_year@?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get@?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@DU?$char_traits@D@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@DD@Z"

.p2align 3
described_vt_time_get_w: .long 1, 0, 0
    .rva "type .?AV?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", "classes .?AV?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", described_vt_time_get_w
    .quad described_vt_time_get_w
"??_7?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@":
"vt_time_get_w":
    .quad "@time_get<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_date_order@?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AW4dateorder@time_base@2@XZ"
    .quad "?do_get_time@?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_date@?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_weekday@?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_monthname@?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_year@?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get@?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@DD@Z"

.p2align 3
described_vt_time_get_g: .long 1, 0, 0
    .rva "type .?AV?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", "classes .?AV?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", described_vt_time_get_g
    .quad described_vt_time_get_g
"??_7?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@":
"vt_time_get_g":
    .quad "@time_get<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_date_order@?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AW4dateorder@time_base@2@XZ"
    .quad "?do_get_time@?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_date@?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_weekday@?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_monthname@?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get_year@?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@@Z"
    .quad "?do_get@?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$istreambuf_iterator@GU?$char_traits@G@std@@@2@V32@0AEAVios_base@2@AEAHPEAUtm@@DD@Z"

.p2align 3
described_vt_time_put_c: .long 1, 0, 0
    .rva "type .?AV?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", "classes .?AV?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", described_vt_time_put_c
    .quad described_vt_time_put_c
"??_7?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@":
"vt_time_put_c":
    .quad "@time_put<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_put@?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@DU?$char_traits@D@std@@@2@V32@AEAVios_base@2@DPEBUtm@@DD@Z"

.p2align 3
described_vt_time_put_w: .long 1, 0, 0
    .rva "type .?AV?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", "classes .?AV?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", described_vt_time_put_w
    .quad described_vt_time_put_w
"??_7?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@":
"vt_time_put_w":
    .quad "@time_put<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_put@?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@2@V32@AEAVios_base@2@_WPEBUtm@@DD@Z"

.p2align 3
described_vt_time_put_g: .long 1, 0, 0
    .rva "type .?AV?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", "classes .?AV?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", described_vt_time_put_g
    .quad described_vt_time_put_g
"??_7?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@":
"vt_time_put_g":
    .quad "@time_put<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_put@?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@MEBA?AV?$ostreambuf_iterator@GU?$char_traits@G@std@@@2@V32@AEAVios_base@2@GPEBUtm@@DD@Z"

.p2align 3
described_vt_ctype_c: .long 1, 0, 0
    .rva "type .?AV?$ctype@D@std@@", "classes .?AV?$ctype@D@std@@", described_vt_ctype_c
    .quad described_vt_ctype_c
"??_7?$ctype@D@std@@6B@":
"vt_ctype_c":
    .quad "@ctype<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_tolower@?$ctype@D@std@@MEBAPEBDPEADPEBD@Z"
    .quad "?do_tolower@?$ctype@D@std@@MEBADD@Z"
    .quad "?do_toupper@?$ctype@D@std@@MEBAPEBDPEADPEBD@Z"
    .quad "?do_toupper@?$ctype@D@std@@MEBADD@Z"
    .quad "?do_widen@?$ctype@D@std@@MEBAPEBDPEBD0PEAD@Z"
    .quad "?do_widen@?$ctype@D@std@@MEBADD@Z"
    .quad "?do_narrow@?$ctype@D@std@@MEBAPEBDPEBD0DPEAD@Z"
    .quad "?do_narrow@?$ctype@D@std@@MEBADDD@Z"

.p2align 3
described_vt_ctype_w: .long 1, 0, 0
    .rva "type .?AV?$ctype@_W@std@@", "classes .?AV?$ctype@_W@std@@", described_vt_ctype_w
    .quad described_vt_ctype_w
"??_7?$ctype@_W@std@@6B@":
"vt_ctype_w":
    .quad "@ctype<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_is@?$ctype@_W@std@@MEBAPEB_WPEB_W0PEAF@Z"
    .quad "?do_is@?$ctype@_W@std@@MEBA_NF_W@Z"
    .quad "?do_scan_is@?$ctype@_W@std@@MEBAPEB_WFPEB_W0@Z"
    .quad "?do_scan_not@?$ctype@_W@std@@MEBAPEB_WFPEB_W0@Z"
    .quad "?do_tolower@?$ctype@_W@std@@MEBAPEB_WPEA_WPEB_W@Z"
    .quad "?do_tolower@?$ctype@_W@std@@MEBA_W_W@Z"
    .quad "?do_toupper@?$ctype@_W@std@@MEBAPEB_WPEA_WPEB_W@Z"
    .quad "?do_toupper@?$ctype@_W@std@@MEBA_W_W@Z"
    .quad "?do_widen@?$ctype@_W@std@@MEBAPEBDPEBD0PEA_W@Z"
    .quad "?do_widen@?$ctype@_W@std@@MEBA_WD@Z"
    .quad "?do_narrow@?$ctype@_W@std@@MEBAPEB_WPEB_W0DPEAD@Z"
    .quad "?do_narrow@?$ctype@_W@std@@MEBAD_WD@Z"

.p2align 3
described_vt_ctype_g: .long 1, 0, 0
    .rva "type .?AV?$ctype@G@std@@", "classes .?AV?$ctype@G@std@@", described_vt_ctype_g
    .quad described_vt_ctype_g
"??_7?$ctype@G@std@@6B@":
"vt_ctype_g":
    .quad "@ctype<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_is@?$ctype@G@std@@MEBAPEBGPEBG0PEAF@Z"
    .quad "?do_is@?$ctype@G@std@@MEBA_NFG@Z"
    .quad "?do_scan_is@?$ctype@G@std@@MEBAPEBGFPEBG0@Z"
    .quad "?do_scan_not@?$ctype@G@std@@MEBAPEBGFPEBG0@Z"
    .quad "?do_tolower@?$ctype@G@std@@MEBAPEBGPEAGPEBG@Z"
    .quad "?do_tolower@?$ctype@G@std@@MEBAGG@Z"
    .quad "?do_toupper@?$ctype@G@std@@MEBAPEBGPEAGPEBG@Z"
    .quad "?do_toupper@?$ctype@G@std@@MEBAGG@Z"
    .quad "?do_widen@?$ctype@G@std@@MEBAPEBDPEBD0PEAG@Z"
    .quad "?do_widen@?$ctype@G@std@@MEBAGD@Z"
    .quad "?do_narrow@?$ctype@G@std@@MEBAPEBGPEBG0DPEAD@Z"
    .quad "?do_narrow@?$ctype@G@std@@MEBADGD@Z"

.p2align 3
described_vt_codecvt_w: .long 1, 0, 0
    .rva "type .?AV?$codecvt@_WDU_Mbstatet@@@std@@", "classes .?AV?$codecvt@_WDU_Mbstatet@@@std@@", described_vt_codecvt_w
    .quad described_vt_codecvt_w
"??_7?$codecvt@_WDU_Mbstatet@@@std@@6B@":
"vt_codecvt_w":
    .quad "@codecvt<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_always_noconv@?$codecvt@_WDU_Mbstatet@@@std@@MEBA_NXZ"
    .quad "?do_max_length@?$codecvt@_WDU_Mbstatet@@@std@@MEBAHXZ"
    .quad "?do_encoding@?$codecvt@_WDU_Mbstatet@@@std@@MEBAHXZ"
    .quad "?do_in@?$codecvt@_WDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1AEAPEBDPEA_W3AEAPEA_W@Z"
    .quad "?do_out@?$codecvt@_WDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEB_W1AEAPEB_WPEAD3AEAPEAD@Z"
    .quad "?do_unshift@?$codecvt@_WDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEAD1AEAPEAD@Z"
    .quad "?do_length@?$codecvt@_WDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1_K@Z"

.p2align 3
described_vt_codecvt_g: .long 1, 0, 0
    .rva "type .?AV?$codecvt@GDU_Mbstatet@@@std@@", "classes .?AV?$codecvt@GDU_Mbstatet@@@std@@", described_vt_codecvt_g
    .quad described_vt_codecvt_g
"??_7?$codecvt@GDU_Mbstatet@@@std@@6B@":
"vt_codecvt_g":
    .quad "@codecvt<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_always_noconv@?$codecvt@GDU_Mbstatet@@@std@@MEBA_NXZ"
    .quad "?do_max_length@?$codecvt@GDU_Mbstatet@@@std@@MEBAHXZ"
    .quad "?do_encoding@?$codecvt@GDU_Mbstatet@@@std@@MEBAHXZ"
    .quad "?do_in@?$codecvt@GDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1AEAPEBDPEAG3AEAPEAG@Z"
    .quad "?do_out@?$codecvt@GDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBG1AEAPEBGPEAD3AEAPEAD@Z"
    .quad "?do_unshift@?$codecvt@GDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEAD1AEAPEAD@Z"
    .quad "?do_length@?$codecvt@GDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1_K@Z"

.p2align 3
described_vt_codecvt_c: .long 1, 0, 0
    .rva "type .?AV?$codecvt@DDU_Mbstatet@@@std@@", "classes .?AV?$codecvt@DDU_Mbstatet@@@std@@", described_vt_codecvt_c
    .quad described_vt_codecvt_c
"??_7?$codecvt@DDU_Mbstatet@@@std@@6B@":
"vt_codecvt_c":
    .quad "@facet::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_always_noconv@?$codecvt@DDU_Mbstatet@@@std@@MEBA_NXZ"
    .quad "?do_max_length@codecvt_base@std@@MEBAHXZ"
    .quad "?do_encoding@codecvt_base@std@@MEBAHXZ"
    .quad "?do_in@?$codecvt@DDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1AEAPEBDPEAD3AEAPEAD@Z"
    .quad "?do_out@?$codecvt@DDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1AEAPEBDPEAD3AEAPEAD@Z"
    .quad "?do_unshift@?$codecvt@DDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEAD1AEAPEAD@Z"
    .quad "?do_length@?$codecvt@DDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1_K@Z"

.p2align 3
described_vt_codecvt_16: .long 1, 0, 0
    .rva "type .?AV?$codecvt@_SDU_Mbstatet@@@std@@", "classes .?AV?$codecvt@_SDU_Mbstatet@@@std@@", described_vt_codecvt_16
    .quad described_vt_codecvt_16
"??_7?$codecvt@_SDU_Mbstatet@@@std@@6B@":
"vt_codecvt_16":
    .quad "@facet::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_always_noconv@?$codecvt@_SDU_Mbstatet@@@std@@MEBA_NXZ"
    .quad "?do_max_length@?$codecvt@_SDU_Mbstatet@@@std@@MEBAHXZ"
    .quad "?do_encoding@?$codecvt@_SDU_Mbstatet@@@std@@MEBAHXZ"
    .quad "?do_in@?$codecvt@_SDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1AEAPEBDPEA_S3AEAPEA_S@Z"
    .quad "?do_out@?$codecvt@_SDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEB_S1AEAPEB_SPEAD3AEAPEAD@Z"
    .quad "?do_unshift@?$codecvt@_SDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEAD1AEAPEAD@Z"
    .quad "?do_length@?$codecvt@_SDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1_K@Z"

.p2align 3
described_vt_codecvt_32: .long 1, 0, 0
    .rva "type .?AV?$codecvt@_UDU_Mbstatet@@@std@@", "classes .?AV?$codecvt@_UDU_Mbstatet@@@std@@", described_vt_codecvt_32
    .quad described_vt_codecvt_32
"??_7?$codecvt@_UDU_Mbstatet@@@std@@6B@":
"vt_codecvt_32":
    .quad "@facet::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_always_noconv@?$codecvt@_UDU_Mbstatet@@@std@@MEBA_NXZ"
    .quad "?do_max_length@?$codecvt@_UDU_Mbstatet@@@std@@MEBAHXZ"
    .quad "?do_encoding@?$codecvt@_UDU_Mbstatet@@@std@@MEBAHXZ"
    .quad "?do_in@?$codecvt@_UDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1AEAPEBDPEA_U3AEAPEA_U@Z"
    .quad "?do_out@?$codecvt@_UDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEB_U1AEAPEB_UPEAD3AEAPEAD@Z"
    .quad "?do_unshift@?$codecvt@_UDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEAD1AEAPEAD@Z"
    .quad "?do_length@?$codecvt@_UDU_Mbstatet@@@std@@MEBAHAEAU_Mbstatet@@PEBD1_K@Z"

.p2align 3
described_vt_codecvt_base: .long 1, 0, 0
    .rva "type .?AVcodecvt_base@std@@", "classes .?AVcodecvt_base@std@@", described_vt_codecvt_base
    .quad described_vt_codecvt_base
"??_7codecvt_base@std@@6B@":
"vt_codecvt_base":
    .quad "@facet::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "?do_always_noconv@codecvt_base@std@@MEBA_NXZ"
    .quad "?do_max_length@codecvt_base@std@@MEBAHXZ"
    .quad "?do_encoding@codecvt_base@std@@MEBAHXZ"

.p2align 3
described_vt_ctype_base: .long 1, 0, 0
    .rva "type .?AUctype_base@std@@", "classes .?AUctype_base@std@@", described_vt_ctype_base
    .quad described_vt_ctype_base
"??_7ctype_base@std@@6B@":
"vt_ctype_base":
    .quad "@facet::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"

.p2align 3
described_vt_time_base: .long 1, 0, 0
    .rva "type .?AUtime_base@std@@", "classes .?AUtime_base@std@@", described_vt_time_base
    .quad described_vt_time_base
"??_7time_base@std@@6B@":
"vt_time_base":
    .quad "@facet::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"

.p2align 3
described_vt_facet: .long 1, 0, 0
    .rva "type .?AVfacet@locale@std@@", "classes .?AVfacet@locale@std@@", described_vt_facet
    .quad described_vt_facet
"??_7facet@locale@std@@6B@":
"vt_facet":
    .quad "@facet::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"

.p2align 3
described_vt_locimp: .long 1, 0, 0
    .rva "type .?AV_Locimp@locale@std@@", "classes .?AV_Locimp@locale@std@@", described_vt_locimp
    .quad described_vt_locimp
"??_7_Locimp@locale@std@@6B@":
"vt_locimp":
    .quad "@locimp::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"

.p2align 3
described_vt_facet_base: .long 1, 0, 0
    .rva "type .?AV_Facet_base@std@@", "classes .?AV_Facet_base@std@@", described_vt_facet_base
    .quad described_vt_facet_base
"??_7_Facet_base@std@@6B@":
"vt_facet_base":
    .quad "@facet::delete"
    .quad abort
    .quad abort

.p2align 3
described_vt_ios_base: .long 1, 0, 0
    .rva "type .?AVios_base@std@@", "classes .?AVios_base@std@@", described_vt_ios_base
    .quad described_vt_ios_base
"??_7ios_base@std@@6B@":
"vt_ios_base":
    .quad "@ios_base::delete"

.p2align 3
described_vt_filebuf_c: .long 1, 0, 0
    .rva "type .?AV?$basic_filebuf@DU?$char_traits@D@std@@@std@@", "classes .?AV?$basic_filebuf@DU?$char_traits@D@std@@@std@@", described_vt_filebuf_c
    .quad described_vt_filebuf_c
"vt_filebuf_c":
    .quad "@filebuf<c>::delete"
    .quad "@filebuf<c>::_Lock"
    .quad "@filebuf<c>::_Unlock"
    .quad "@filebuf<c>::overflow"
    .quad "@filebuf<c>::pbackfail"
    .quad "?showmanyc@?$basic_streambuf@DU?$char_traits@D@std@@@std@@MEAA_JXZ"
    .quad "@filebuf<c>::underflow"
    .quad "@filebuf<c>::uflow"
    .quad "@filebuf<c>::xsgetn"
    .quad "@filebuf<c>::xsputn"
    .quad "@filebuf<c>::seekoff"
    .quad "@filebuf<c>::seekpos"
    .quad "@filebuf<c>::setbuf"
    .quad "@filebuf<c>::sync"
    .quad "@filebuf<c>::imbue"

.p2align 3
described_vt_numpunct_c: .long 1, 0, 0
    .rva "type .?AV?$numpunct@D@std@@", "classes .?AV?$numpunct@D@std@@", described_vt_numpunct_c
    .quad described_vt_numpunct_c
"vt_numpunct_c":
    .quad "@numpunct<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@numpunct<c>::do_decimal_point"
    .quad "@numpunct<c>::do_thousands_sep"
    .quad "@numpunct<c>::do_grouping"
    .quad "@numpunct<c>::do_falsename"
    .quad "@numpunct<c>::do_truename"

.p2align 3
described_vt_collate_c: .long 1, 0, 0
    .rva "type .?AV?$collate@D@std@@", "classes .?AV?$collate@D@std@@", described_vt_collate_c
    .quad described_vt_collate_c
"vt_collate_c":
    .quad "@collate<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@collate<c>::do_compare"
    .quad "@collate<c>::do_transform"
    .quad "@collate<c>::do_hash"

.p2align 3
described_vt_messages_c: .long 1, 0, 0
    .rva "type .?AV?$messages@D@std@@", "classes .?AV?$messages@D@std@@", described_vt_messages_c
    .quad described_vt_messages_c
"vt_messages_c":
    .quad "@messages<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@messages<c>::do_open"
    .quad "@messages<c>::do_get"
    .quad "@messages<c>::do_close"

.p2align 3
described_vt_moneypunct_c: .long 1, 0, 0
    .rva "type .?AV?$moneypunct@D$0A@@std@@", "classes .?AV?$moneypunct@D$0A@@std@@", described_vt_moneypunct_c
    .quad described_vt_moneypunct_c
"vt_moneypunct_c":
    .quad "@moneypunct<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@moneypunct<c>::do_decimal_point"
    .quad "@moneypunct<c>::do_thousands_sep"
    .quad "@moneypunct<c>::do_grouping"
    .quad "@moneypunct<c>::do_curr_symbol"
    .quad "@moneypunct<c>::do_positive_sign"
    .quad "@moneypunct<c>::do_negative_sign"
    .quad "@moneypunct<c>::do_frac_digits"
    .quad "@moneypunct<c>::do_pos_format"
    .quad "@moneypunct<c>::do_neg_format"

.p2align 3
described_vt_moneypunct_intl_c: .long 1, 0, 0
    .rva "type .?AV?$moneypunct@D$00@std@@", "classes .?AV?$moneypunct@D$00@std@@", described_vt_moneypunct_intl_c
    .quad described_vt_moneypunct_intl_c
"vt_moneypunct_intl_c":
    .quad "@moneypunct<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@moneypunct<c>::do_decimal_point"
    .quad "@moneypunct<c>::do_thousands_sep"
    .quad "@moneypunct<c>::do_grouping"
    .quad "@moneypunct<c>::do_curr_symbol"
    .quad "@moneypunct<c>::do_positive_sign"
    .quad "@moneypunct<c>::do_negative_sign"
    .quad "@moneypunct<c>::do_frac_digits"
    .quad "@moneypunct<c>::do_pos_format"
    .quad "@moneypunct<c>::do_neg_format"

.p2align 3
described_vt_money_get_c: .long 1, 0, 0
    .rva "type .?AV?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", "classes .?AV?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", described_vt_money_get_c
    .quad described_vt_money_get_c
"vt_money_get_c":
    .quad "@money_get<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@money_get<c>::do_get(string<c>&)"
    .quad "@money_get<c>::do_get(ldouble&)"

.p2align 3
described_vt_money_put_c: .long 1, 0, 0
    .rva "type .?AV?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", "classes .?AV?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@", described_vt_money_put_c
    .quad described_vt_money_put_c
"vt_money_put_c":
    .quad "@money_put<c>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@money_put<c>::do_put(const string<c>&)"
    .quad "@money_put<c>::do_put(ldouble)"

.p2align 3
described_vt_filebuf_w: .long 1, 0, 0
    .rva "type .?AV?$basic_filebuf@_WU?$char_traits@_W@std@@@std@@", "classes .?AV?$basic_filebuf@_WU?$char_traits@_W@std@@@std@@", described_vt_filebuf_w
    .quad described_vt_filebuf_w
"vt_filebuf_w":
    .quad "@filebuf<w>::delete"
    .quad "@filebuf<w>::_Lock"
    .quad "@filebuf<w>::_Unlock"
    .quad "@filebuf<w>::overflow"
    .quad "@filebuf<w>::pbackfail"
    .quad "?showmanyc@?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@MEAA_JXZ"
    .quad "@filebuf<w>::underflow"
    .quad "@filebuf<w>::uflow"
    .quad "@filebuf<w>::xsgetn"
    .quad "@filebuf<w>::xsputn"
    .quad "@filebuf<w>::seekoff"
    .quad "@filebuf<w>::seekpos"
    .quad "@filebuf<w>::setbuf"
    .quad "@filebuf<w>::sync"
    .quad "@filebuf<w>::imbue"

.p2align 3
described_vt_numpunct_w: .long 1, 0, 0
    .rva "type .?AV?$numpunct@_W@std@@", "classes .?AV?$numpunct@_W@std@@", described_vt_numpunct_w
    .quad described_vt_numpunct_w
"vt_numpunct_w":
    .quad "@numpunct<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@numpunct<w>::do_decimal_point"
    .quad "@numpunct<w>::do_thousands_sep"
    .quad "@numpunct<w>::do_grouping"
    .quad "@numpunct<w>::do_falsename"
    .quad "@numpunct<w>::do_truename"

.p2align 3
described_vt_collate_w: .long 1, 0, 0
    .rva "type .?AV?$collate@_W@std@@", "classes .?AV?$collate@_W@std@@", described_vt_collate_w
    .quad described_vt_collate_w
"vt_collate_w":
    .quad "@collate<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@collate<w>::do_compare"
    .quad "@collate<w>::do_transform"
    .quad "@collate<w>::do_hash"

.p2align 3
described_vt_messages_w: .long 1, 0, 0
    .rva "type .?AV?$messages@_W@std@@", "classes .?AV?$messages@_W@std@@", described_vt_messages_w
    .quad described_vt_messages_w
"vt_messages_w":
    .quad "@messages<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@messages<w>::do_open"
    .quad "@messages<w>::do_get"
    .quad "@messages<w>::do_close"

.p2align 3
described_vt_moneypunct_w: .long 1, 0, 0
    .rva "type .?AV?$moneypunct@_W$0A@@std@@", "classes .?AV?$moneypunct@_W$0A@@std@@", described_vt_moneypunct_w
    .quad described_vt_moneypunct_w
"vt_moneypunct_w":
    .quad "@moneypunct<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@moneypunct<w>::do_decimal_point"
    .quad "@moneypunct<w>::do_thousands_sep"
    .quad "@moneypunct<w>::do_grouping"
    .quad "@moneypunct<w>::do_curr_symbol"
    .quad "@moneypunct<w>::do_positive_sign"
    .quad "@moneypunct<w>::do_negative_sign"
    .quad "@moneypunct<w>::do_frac_digits"
    .quad "@moneypunct<w>::do_pos_format"
    .quad "@moneypunct<w>::do_neg_format"

.p2align 3
described_vt_moneypunct_intl_w: .long 1, 0, 0
    .rva "type .?AV?$moneypunct@_W$00@std@@", "classes .?AV?$moneypunct@_W$00@std@@", described_vt_moneypunct_intl_w
    .quad described_vt_moneypunct_intl_w
"vt_moneypunct_intl_w":
    .quad "@moneypunct<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@moneypunct<w>::do_decimal_point"
    .quad "@moneypunct<w>::do_thousands_sep"
    .quad "@moneypunct<w>::do_grouping"
    .quad "@moneypunct<w>::do_curr_symbol"
    .quad "@moneypunct<w>::do_positive_sign"
    .quad "@moneypunct<w>::do_negative_sign"
    .quad "@moneypunct<w>::do_frac_digits"
    .quad "@moneypunct<w>::do_pos_format"
    .quad "@moneypunct<w>::do_neg_format"

.p2align 3
described_vt_money_get_w: .long 1, 0, 0
    .rva "type .?AV?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", "classes .?AV?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", described_vt_money_get_w
    .quad described_vt_money_get_w
"vt_money_get_w":
    .quad "@money_get<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@money_get<w>::do_get(string<w>&)"
    .quad "@money_get<w>::do_get(ldouble&)"

.p2align 3
described_vt_money_put_w: .long 1, 0, 0
    .rva "type .?AV?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", "classes .?AV?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@", described_vt_money_put_w
    .quad described_vt_money_put_w
"vt_money_put_w":
    .quad "@money_put<w>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@money_put<w>::do_put(const string<w>&)"
    .quad "@money_put<w>::do_put(ldouble)"

.p2align 3
described_vt_filebuf_g: .long 1, 0, 0
    .rva "type .?AV?$basic_filebuf@GU?$char_traits@G@std@@@std@@", "classes .?AV?$basic_filebuf@GU?$char_traits@G@std@@@std@@", described_vt_filebuf_g
    .quad described_vt_filebuf_g
"vt_filebuf_g":
    .quad "@filebuf<g>::delete"
    .quad "@filebuf<g>::_Lock"
    .quad "@filebuf<g>::_Unlock"
    .quad "@filebuf<g>::overflow"
    .quad "@filebuf<g>::pbackfail"
    .quad "?showmanyc@?$basic_streambuf@GU?$char_traits@G@std@@@std@@MEAA_JXZ"
    .quad "@filebuf<g>::underflow"
    .quad "@filebuf<g>::uflow"
    .quad "@filebuf<g>::xsgetn"
    .quad "@filebuf<g>::xsputn"
    .quad "@filebuf<g>::seekoff"
    .quad "@filebuf<g>::seekpos"
    .quad "@filebuf<g>::setbuf"
    .quad "@filebuf<g>::sync"
    .quad "@filebuf<g>::imbue"

.p2align 3
described_vt_numpunct_g: .long 1, 0, 0
    .rva "type .?AV?$numpunct@G@std@@", "classes .?AV?$numpunct@G@std@@", described_vt_numpunct_g
    .quad described_vt_numpunct_g
"vt_numpunct_g":
    .quad "@numpunct<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@numpunct<g>::do_decimal_point"
    .quad "@numpunct<g>::do_thousands_sep"
    .quad "@numpunct<g>::do_grouping"
    .quad "@numpunct<g>::do_falsename"
    .quad "@numpunct<g>::do_truename"

.p2align 3
described_vt_collate_g: .long 1, 0, 0
    .rva "type .?AV?$collate@G@std@@", "classes .?AV?$collate@G@std@@", described_vt_collate_g
    .quad described_vt_collate_g
"vt_collate_g":
    .quad "@collate<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@collate<g>::do_compare"
    .quad "@collate<g>::do_transform"
    .quad "@collate<g>::do_hash"

.p2align 3
described_vt_messages_g: .long 1, 0, 0
    .rva "type .?AV?$messages@G@std@@", "classes .?AV?$messages@G@std@@", described_vt_messages_g
    .quad described_vt_messages_g
"vt_messages_g":
    .quad "@messages<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@messages<g>::do_open"
    .quad "@messages<g>::do_get"
    .quad "@messages<g>::do_close"

.p2align 3
described_vt_moneypunct_g: .long 1, 0, 0
    .rva "type .?AV?$moneypunct@G$0A@@std@@", "classes .?AV?$moneypunct@G$0A@@std@@", described_vt_moneypunct_g
    .quad described_vt_moneypunct_g
"vt_moneypunct_g":
    .quad "@moneypunct<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@moneypunct<g>::do_decimal_point"
    .quad "@moneypunct<g>::do_thousands_sep"
    .quad "@moneypunct<g>::do_grouping"
    .quad "@moneypunct<g>::do_curr_symbol"
    .quad "@moneypunct<g>::do_positive_sign"
    .quad "@moneypunct<g>::do_negative_sign"
    .quad "@moneypunct<g>::do_frac_digits"
    .quad "@moneypunct<g>::do_pos_format"
    .quad "@moneypunct<g>::do_neg_format"

.p2align 3
described_vt_moneypunct_intl_g: .long 1, 0, 0
    .rva "type .?AV?$moneypunct@G$00@std@@", "classes .?AV?$moneypunct@G$00@std@@", described_vt_moneypunct_intl_g
    .quad described_vt_moneypunct_intl_g
"vt_moneypunct_intl_g":
    .quad "@moneypunct<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@moneypunct<g>::do_decimal_point"
    .quad "@moneypunct<g>::do_thousands_sep"
    .quad "@moneypunct<g>::do_grouping"
    .quad "@moneypunct<g>::do_curr_symbol"
    .quad "@moneypunct<g>::do_positive_sign"
    .quad "@moneypunct<g>::do_negative_sign"
    .quad "@moneypunct<g>::do_frac_digits"
    .quad "@moneypunct<g>::do_pos_format"
    .quad "@moneypunct<g>::do_neg_format"

.p2align 3
described_vt_money_get_g: .long 1, 0, 0
    .rva "type .?AV?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", "classes .?AV?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", described_vt_money_get_g
    .quad described_vt_money_get_g
"vt_money_get_g":
    .quad "@money_get<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@money_get<g>::do_get(string<g>&)"
    .quad "@money_get<g>::do_get(ldouble&)"

.p2align 3
described_vt_money_put_g: .long 1, 0, 0
    .rva "type .?AV?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", "classes .?AV?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@", described_vt_money_put_g
    .quad described_vt_money_put_g
"vt_money_put_g":
    .quad "@money_put<g>::delete"
    .quad "?_Incref@facet@locale@std@@UEAAXXZ"
    .quad "?_Decref@facet@locale@std@@UEAAPEAV_Facet_base@3@XZ"
    .quad "@money_put<g>::do_put(const string<g>&)"
    .quad "@money_put<g>::do_put(ldouble)"

.p2align 3
described_vt_exception_0: .long 1, 0, 0
    .rva "type .?AVexception@std@@", "classes .?AVexception@std@@", described_vt_exception_0
    .quad described_vt_exception_0
"vt_exception_0":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_1: .long 1, 0, 0
    .rva "type .?AVbad_alloc@std@@", "classes .?AVbad_alloc@std@@", described_vt_exception_1
    .quad described_vt_exception_1
"vt_exception_1":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_2: .long 1, 0, 0
    .rva "type .?AVbad_exception@std@@", "classes .?AVbad_exception@std@@", described_vt_exception_2
    .quad described_vt_exception_2
"vt_exception_2":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_3: .long 1, 0, 0
    .rva "type .?AVbad_cast@std@@", "classes .?AVbad_cast@std@@", described_vt_exception_3
    .quad described_vt_exception_3
"vt_exception_3":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_4: .long 1, 0, 0
    .rva "type .?AVbad_function_call@std@@", "classes .?AVbad_function_call@std@@", described_vt_exception_4
    .quad described_vt_exception_4
"vt_exception_4":
    .quad exception_delete
    .quad exception_what_call

.p2align 3
described_vt_exception_5: .long 1, 0, 0
    .rva "type .?AVlogic_error@std@@", "classes .?AVlogic_error@std@@", described_vt_exception_5
    .quad described_vt_exception_5
"vt_exception_5":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_6: .long 1, 0, 0
    .rva "type .?AVinvalid_argument@std@@", "classes .?AVinvalid_argument@std@@", described_vt_exception_6
    .quad described_vt_exception_6
"vt_exception_6":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_7: .long 1, 0, 0
    .rva "type .?AVlength_error@std@@", "classes .?AVlength_error@std@@", described_vt_exception_7
    .quad described_vt_exception_7
"vt_exception_7":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_8: .long 1, 0, 0
    .rva "type .?AVout_of_range@std@@", "classes .?AVout_of_range@std@@", described_vt_exception_8
    .quad described_vt_exception_8
"vt_exception_8":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_9: .long 1, 0, 0
    .rva "type .?AVfuture_error@std@@", "classes .?AVfuture_error@std@@", described_vt_exception_9
    .quad described_vt_exception_9
"vt_exception_9":
    .quad exception_delete
    .quad exception_what_future

.p2align 3
described_vt_exception_10: .long 1, 0, 0
    .rva "type .?AVruntime_error@std@@", "classes .?AVruntime_error@std@@", described_vt_exception_10
    .quad described_vt_exception_10
"vt_exception_10":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_11: .long 1, 0, 0
    .rva "type .?AVoverflow_error@std@@", "classes .?AVoverflow_error@std@@", described_vt_exception_11
    .quad described_vt_exception_11
"vt_exception_11":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_12: .long 1, 0, 0
    .rva "type .?AVregex_error@std@@", "classes .?AVregex_error@std@@", described_vt_exception_12
    .quad described_vt_exception_12
"vt_exception_12":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_13: .long 1, 0, 0
    .rva "type .?AV_System_error@std@@", "classes .?AV_System_error@std@@", described_vt_exception_13
    .quad described_vt_exception_13
"vt_exception_13":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_14: .long 1, 0, 0
    .rva "type .?AVsystem_error@std@@", "classes .?AVsystem_error@std@@", described_vt_exception_14
    .quad described_vt_exception_14
"vt_exception_14":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_exception_15: .long 1, 0, 0
    .rva "type .?AVfailure@ios_base@std@@", "classes .?AVfailure@ios_base@std@@", described_vt_exception_15
    .quad described_vt_exception_15
"vt_exception_15":
    .quad exception_delete
    .quad exception_what

.p2align 3
described_vt_generic_category: .long 1, 0, 0
    .rva "type .?AV_Generic_error_category@std@@", "classes .?AV_Generic_error_category@std@@", described_vt_generic_category
    .quad described_vt_generic_category
"vt_generic_category":
    .quad category_delete
    .quad category_generic_name
    .quad category_generic_message
    .quad category_condition
    .quad category_is_code
    .quad category_is_condition

.p2align 3
described_vt_iostream_category: .long 1, 0, 0
    .rva "type .?AV_Iostream_error_category2@std@@", "classes .?AV_Iostream_error_category2@std@@", described_vt_iostream_category
    .quad described_vt_iostream_category
"vt_iostream_category":
    .quad category_delete
    .quad category_iostream_name
    .quad category_iostream_message
    .quad category_condition
    .quad category_is_code
    .quad category_is_condition

.p2align 3
described_vt_system_category: .long 1, 0, 0
    .rva "type .?AV_System_error_category@std@@", "classes .?AV_System_error_category@std@@", described_vt_system_category
    .quad described_vt_system_category
"vt_system_category":
    .quad category_delete
    .quad category_system_name
    .quad category_system_message
    .quad category_system_condition
    .quad category_is_code
    .quad category_is_condition

.p2align 3
described_vt_future_category: .long 1, 0, 0
    .rva "type .?AV_Future_error_category2@std@@", "classes .?AV_Future_error_category2@std@@", described_vt_future_category
    .quad described_vt_future_category
"vt_future_category":
    .quad category_delete
    .quad category_future_name
    .quad category_future_message
    .quad category_condition
    .quad category_is_code
    .quad category_is_condition

.p2align 3
vt_exception_ptr: .quad kept_destroy, kept_delete, kept_nothing, kept_nothing

# --- Where the virtual base is ---
.p2align 2
"??_8?$basic_iostream@DU?$char_traits@D@std@@@std@@7B?$basic_istream@DU?$char_traits@D@std@@@1@@":
bt_iostream_in_c: .long 0, 32
.p2align 2
"??_8?$basic_iostream@DU?$char_traits@D@std@@@std@@7B?$basic_ostream@DU?$char_traits@D@std@@@1@@":
bt_iostream_out_c: .long 0, 16
.p2align 2
"??_8?$basic_iostream@GU?$char_traits@G@std@@@std@@7B?$basic_istream@GU?$char_traits@G@std@@@1@@":
bt_iostream_in_g: .long 0, 32
.p2align 2
"??_8?$basic_iostream@GU?$char_traits@G@std@@@std@@7B?$basic_ostream@GU?$char_traits@G@std@@@1@@":
bt_iostream_out_g: .long 0, 16
.p2align 2
"??_8?$basic_iostream@_WU?$char_traits@_W@std@@@std@@7B?$basic_istream@_WU?$char_traits@_W@std@@@1@@":
bt_iostream_in_w: .long 0, 32
.p2align 2
"??_8?$basic_iostream@_WU?$char_traits@_W@std@@@std@@7B?$basic_ostream@_WU?$char_traits@_W@std@@@1@@":
bt_iostream_out_w: .long 0, 16
.p2align 2
"??_8?$basic_istream@DU?$char_traits@D@std@@@std@@7B@":
bt_istream_c: .long 0, 24
.p2align 2
"??_8?$basic_istream@GU?$char_traits@G@std@@@std@@7B@":
bt_istream_g: .long 0, 24
.p2align 2
"??_8?$basic_istream@_WU?$char_traits@_W@std@@@std@@7B@":
bt_istream_w: .long 0, 24
.p2align 2
"??_8?$basic_ostream@DU?$char_traits@D@std@@@std@@7B@":
bt_ostream_c: .long 0, 16
.p2align 2
"??_8?$basic_ostream@GU?$char_traits@G@std@@@std@@7B@":
bt_ostream_g: .long 0, 16
.p2align 2
"??_8?$basic_ostream@_WU?$char_traits@_W@std@@@std@@7B@":
bt_ostream_w: .long 0, 16

# --- What is needed to throw each exception ---

.p2align 2
catch_0: .long 0
    .rva "type .?AVexception@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_0
throw_0: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_0
caught_0: .long 1
    .rva catch_0
.p2align 2
catch_1: .long 16
    .rva "type .?AVbad_alloc@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_1
throw_1: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_1
caught_1: .long 2
    .rva catch_1, catch_0
.p2align 2
catch_2: .long 0
    .rva "type .?AVbad_exception@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_2
throw_2: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_2
caught_2: .long 2
    .rva catch_2, catch_0
.p2align 2
catch_3: .long 0
    .rva "type .?AVbad_cast@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_3
throw_3: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_3
caught_3: .long 2
    .rva catch_3, catch_0
.p2align 2
catch_4: .long 0
    .rva "type .?AVbad_function_call@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_4
throw_4: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_4
caught_4: .long 2
    .rva catch_4, catch_0
.p2align 2
catch_5: .long 0
    .rva "type .?AVlogic_error@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_5
throw_5: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_5
caught_5: .long 2
    .rva catch_5, catch_0
.p2align 2
catch_6: .long 0
    .rva "type .?AVinvalid_argument@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_6
throw_6: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_6
caught_6: .long 3
    .rva catch_6, catch_5, catch_0
.p2align 2
catch_7: .long 0
    .rva "type .?AVlength_error@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_7
throw_7: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_7
caught_7: .long 3
    .rva catch_7, catch_5, catch_0
.p2align 2
catch_8: .long 0
    .rva "type .?AVout_of_range@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_8
throw_8: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_8
caught_8: .long 3
    .rva catch_8, catch_5, catch_0
.p2align 2
catch_9: .long 0
    .rva "type .?AVfuture_error@std@@"
    .long 0, -1, 0, 40
    .rva exception_copy_9
throw_9: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_9
caught_9: .long 3
    .rva catch_9, catch_5, catch_0
.p2align 2
catch_10: .long 0
    .rva "type .?AVruntime_error@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_10
throw_10: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_10
caught_10: .long 2
    .rva catch_10, catch_0
.p2align 2
catch_11: .long 0
    .rva "type .?AVoverflow_error@std@@"
    .long 0, -1, 0, 24
    .rva exception_copy_11
throw_11: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_11
caught_11: .long 3
    .rva catch_11, catch_10, catch_0
.p2align 2
catch_12: .long 0
    .rva "type .?AVregex_error@std@@"
    .long 0, -1, 0, 32
    .rva exception_copy_12
throw_12: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_12
caught_12: .long 3
    .rva catch_12, catch_10, catch_0
.p2align 2
catch_13: .long 0
    .rva "type .?AV_System_error@std@@"
    .long 0, -1, 0, 40
    .rva exception_copy_13
throw_13: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_13
caught_13: .long 3
    .rva catch_13, catch_10, catch_0
.p2align 2
catch_14: .long 0
    .rva "type .?AVsystem_error@std@@"
    .long 0, -1, 0, 40
    .rva exception_copy_14
throw_14: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_14
caught_14: .long 4
    .rva catch_14, catch_13, catch_10, catch_0
.p2align 2
catch_15: .long 0
    .rva "type .?AVfailure@ios_base@std@@"
    .long 0, -1, 0, 40
    .rva exception_copy_15
throw_15: .long 0
    .rva exception_destroy
    .long 0
    .rva caught_15
caught_15: .long 5
    .rva catch_15, catch_14, catch_13, catch_10, catch_0
.p2align 3
exception_classes:
    .quad vt_exception_0, throw_0, 24
    .quad vt_exception_1, throw_1, 24
    .quad vt_exception_2, throw_2, 24
    .quad vt_exception_3, throw_3, 24
    .quad vt_exception_4, throw_4, 24
    .quad vt_exception_5, throw_5, 24
    .quad vt_exception_6, throw_6, 24
    .quad vt_exception_7, throw_7, 24
    .quad vt_exception_8, throw_8, 24
    .quad vt_exception_9, throw_9, 40
    .quad vt_exception_10, throw_10, 24
    .quad vt_exception_11, throw_11, 24
    .quad vt_exception_12, throw_12, 32
    .quad vt_exception_13, throw_13, 40
    .quad vt_exception_14, throw_14, 40
    .quad vt_exception_15, throw_15, 40

# --- Constants ---

.p2align 3
"_Hugeval": .long 0, 0x7FF00000
"_Inf": .long 0, 0x7FF00000
"_LInf": .long 0, 0x7FF00000
"_Nan": .long 0, 0x7FF80000
"_LNan": .long 0, 0x7FF80000
"_Snan": .long 1, 0x7FF00000
"_LSnan": .long 1, 0x7FF00000
"_Denorm": .long 1, 0
"_LDenorm": .long 1, 0
"_FInf": .long 0x7F800000
"_FNan": .long 0x7FC00000
"_FSnan": .long 0x7F800001
"_FDenorm": .long 1
.p2align 3
"?_BADOFF@std@@3_JB": .quad -1
.p2align 3
"?table_size@?$ctype@D@std@@2_KB": .quad 256
"?_Src@?1??_Getffld@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@DU?$char_traits@D@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB": .asciz "0123456789-+Ee"
"?_Src@?1??_Getffld@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@GU?$char_traits@G@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB": .asciz "0123456789-+Ee"
"?_Src@?1??_Getffld@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB": .asciz "0123456789-+Ee"
"?_Src@?1??_Getffldx@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@DU?$char_traits@D@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB": .asciz "0123456789ABCDEFabcdef-+XxPp"
"?_Src@?1??_Getffldx@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@GU?$char_traits@G@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB": .asciz "0123456789ABCDEFabcdef-+XxPp"
"?_Src@?1??_Getffldx@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB": .asciz "0123456789ABCDEFabcdef-+XxPp"
"?_Src@?1??_Getifld@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@DU?$char_traits@D@std@@@3@1HAEBVlocale@3@@Z@4QBDB": .asciz "0123456789ABCDEFabcdef-+Xx"
"?_Src@?1??_Getifld@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@GU?$char_traits@G@std@@@3@1HAEBVlocale@3@@Z@4QBDB": .asciz "0123456789ABCDEFabcdef-+Xx"
"?_Src@?1??_Getifld@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@3@1HAEBVlocale@3@@Z@4QBDB": .asciz "0123456789ABCDEFabcdef-+Xx"
"?intl@?$moneypunct@D$00@std@@2_NB": .byte 1
"?intl@?$moneypunct@D$0A@@std@@2_NB": .byte 0
"?intl@?$moneypunct@G$00@std@@2_NB": .byte 1
"?intl@?$moneypunct@G$0A@@std@@2_NB": .byte 0
"?intl@?$moneypunct@_W$00@std@@2_NB": .byte 1
"?intl@?$moneypunct@_W$0A@@std@@2_NB": .byte 0

# --- Variables ---

.section .data,"dw"
.p2align 3
"?id@?$codecvt@DDU_Mbstatet@@@std@@2V0locale@2@A":
id_codecvt_c: .quad 0
sv_codecvt_c: .quad 0
"?id@?$codecvt@GDU_Mbstatet@@@std@@2V0locale@2@A":
id_codecvt_g: .quad 0
sv_codecvt_g: .quad 0
"?id@?$codecvt@_WDU_Mbstatet@@@std@@2V0locale@2@A":
id_codecvt_w: .quad 0
sv_codecvt_w: .quad 0
"?id@?$collate@D@std@@2V0locale@2@A":
id_collate_c: .quad 0
sv_collate_c: .quad 0
"?id@?$collate@G@std@@2V0locale@2@A":
id_collate_g: .quad 0
sv_collate_g: .quad 0
"?id@?$collate@_W@std@@2V0locale@2@A":
id_collate_w: .quad 0
sv_collate_w: .quad 0
"?id@?$ctype@D@std@@2V0locale@2@A":
id_ctype_c: .quad 0
sv_ctype_c: .quad 0
"?id@?$ctype@G@std@@2V0locale@2@A":
id_ctype_g: .quad 0
sv_ctype_g: .quad 0
"?id@?$ctype@_W@std@@2V0locale@2@A":
id_ctype_w: .quad 0
sv_ctype_w: .quad 0
"?id@?$messages@D@std@@2V0locale@2@A":
id_messages_c: .quad 0
sv_messages_c: .quad 0
"?id@?$messages@G@std@@2V0locale@2@A":
id_messages_g: .quad 0
sv_messages_g: .quad 0
"?id@?$messages@_W@std@@2V0locale@2@A":
id_messages_w: .quad 0
sv_messages_w: .quad 0
"?id@?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A":
id_money_get_c: .quad 0
sv_money_get_c: .quad 0
"?id@?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A":
id_money_get_g: .quad 0
sv_money_get_g: .quad 0
"?id@?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A":
id_money_get_w: .quad 0
sv_money_get_w: .quad 0
"?id@?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A":
id_money_put_c: .quad 0
sv_money_put_c: .quad 0
"?id@?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A":
id_money_put_g: .quad 0
sv_money_put_g: .quad 0
"?id@?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A":
id_money_put_w: .quad 0
sv_money_put_w: .quad 0
"?id@?$moneypunct@D$00@std@@2V0locale@2@A":
id_moneypunct_intl_c: .quad 0
sv_moneypunct_intl_c: .quad 0
"?id@?$moneypunct@D$0A@@std@@2V0locale@2@A":
id_moneypunct_c: .quad 0
sv_moneypunct_c: .quad 0
"?id@?$moneypunct@G$00@std@@2V0locale@2@A":
id_moneypunct_intl_g: .quad 0
sv_moneypunct_intl_g: .quad 0
"?id@?$moneypunct@G$0A@@std@@2V0locale@2@A":
id_moneypunct_g: .quad 0
sv_moneypunct_g: .quad 0
"?id@?$moneypunct@_W$00@std@@2V0locale@2@A":
id_moneypunct_intl_w: .quad 0
sv_moneypunct_intl_w: .quad 0
"?id@?$moneypunct@_W$0A@@std@@2V0locale@2@A":
id_moneypunct_w: .quad 0
sv_moneypunct_w: .quad 0
"?id@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A":
id_num_get_c: .quad 0
sv_num_get_c: .quad 0
"?id@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A":
id_num_get_g: .quad 0
sv_num_get_g: .quad 0
"?id@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A":
id_num_get_w: .quad 0
sv_num_get_w: .quad 0
"?id@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A":
id_num_put_c: .quad 0
sv_num_put_c: .quad 0
"?id@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A":
id_num_put_g: .quad 0
sv_num_put_g: .quad 0
"?id@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A":
id_num_put_w: .quad 0
sv_num_put_w: .quad 0
"?id@?$numpunct@D@std@@2V0locale@2@A":
id_numpunct_c: .quad 0
sv_numpunct_c: .quad 0
"?id@?$numpunct@G@std@@2V0locale@2@A":
id_numpunct_g: .quad 0
sv_numpunct_g: .quad 0
"?id@?$numpunct@_W@std@@2V0locale@2@A":
id_numpunct_w: .quad 0
sv_numpunct_w: .quad 0
"?id@?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A":
id_time_get_c: .quad 0
sv_time_get_c: .quad 0
"?id@?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A":
id_time_get_g: .quad 0
sv_time_get_g: .quad 0
"?id@?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A":
id_time_get_w: .quad 0
sv_time_get_w: .quad 0
"?id@?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A":
id_time_put_c: .quad 0
sv_time_put_c: .quad 0
"?id@?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A":
id_time_put_g: .quad 0
sv_time_put_g: .quad 0
"?id@?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A":
id_time_put_w: .quad 0
sv_time_put_w: .quad 0
id_codecvt_16: .quad 0
sv_codecvt_16: .quad 0
id_codecvt_32: .quad 0
sv_codecvt_32: .quad 0
"?_Clocptr@_Locimp@locale@std@@0PEAV123@EA":
classic_list: .quad 0
"?_Raise_handler@std@@3P6AXAEBVexception@stdext@@@ZEA": .quad 0
"?_Ptr_cerr@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA": .quad cerr_c
"?_Ptr_cin@std@@3PEAV?$basic_istream@DU?$char_traits@D@std@@@1@EA": .quad cin_c
"?_Ptr_clog@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA": .quad clog_c
"?_Ptr_cout@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA": .quad cout_c
"?_Ptr_wcerr@std@@3PEAV?$basic_ostream@GU?$char_traits@G@std@@@1@EA": .quad cerr_g
"?_Ptr_wcerr@std@@3PEAV?$basic_ostream@_WU?$char_traits@_W@std@@@1@EA": .quad cerr_w
"?_Ptr_wcin@std@@3PEAV?$basic_istream@GU?$char_traits@G@std@@@1@EA": .quad cin_g
"?_Ptr_wcin@std@@3PEAV?$basic_istream@_WU?$char_traits@_W@std@@@1@EA": .quad cin_w
"?_Ptr_wclog@std@@3PEAV?$basic_ostream@GU?$char_traits@G@std@@@1@EA": .quad clog_g
"?_Ptr_wclog@std@@3PEAV?$basic_ostream@_WU?$char_traits@_W@std@@@1@EA": .quad clog_w
"?_Ptr_wcout@std@@3PEAV?$basic_ostream@GU?$char_traits@G@std@@@1@EA": .quad cout_g
"?_Ptr_wcout@std@@3PEAV?$basic_ostream@_WU?$char_traits@_W@std@@@1@EA": .quad cout_w
"?_Id_cnt@id@locale@std@@0HA":
id_count: .long 0
"?_Index@ios_base@std@@0HA":
ios_index: .long 0
"?_Init_cnt@Init@ios_base@std@@0HA":
init_count: .long -1
"?_Init_cnt@_UShinit@std@@0HA":
init_count_g: .long -1
"?_Init_cnt@_Winit@std@@0HA":
init_count_w: .long -1
"?_Sync@ios_base@std@@0_NA":
ios_sync: .byte 1
.p2align 4
"?cerr@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A":
cerr_c: .zero 112
.p2align 4
"?cin@std@@3V?$basic_istream@DU?$char_traits@D@std@@@1@A":
cin_c: .zero 120
.p2align 4
"?clog@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A":
clog_c: .zero 112
.p2align 4
"?cout@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A":
cout_c: .zero 112
.p2align 4
"?wcerr@std@@3V?$basic_ostream@GU?$char_traits@G@std@@@1@A":
cerr_g: .zero 112
.p2align 4
"?wcerr@std@@3V?$basic_ostream@_WU?$char_traits@_W@std@@@1@A":
cerr_w: .zero 112
.p2align 4
"?wcin@std@@3V?$basic_istream@GU?$char_traits@G@std@@@1@A":
cin_g: .zero 120
.p2align 4
"?wcin@std@@3V?$basic_istream@_WU?$char_traits@_W@std@@@1@A":
cin_w: .zero 120
.p2align 4
"?wclog@std@@3V?$basic_ostream@GU?$char_traits@G@std@@@1@A":
clog_g: .zero 112
.p2align 4
"?wclog@std@@3V?$basic_ostream@_WU?$char_traits@_W@std@@@1@A":
clog_w: .zero 112
.p2align 4
"?wcout@std@@3V?$basic_ostream@GU?$char_traits@G@std@@@1@A":
cout_g: .zero 112
.p2align 4
"?wcout@std@@3V?$basic_ostream@_WU?$char_traits@_W@std@@@1@A":
cout_w: .zero 112

.globl vt_sbuf_c
.globl vt_sbuf_w
.globl vt_sbuf_g
.globl vt_ios_c
.globl vt_ios_w
.globl vt_ios_g
.globl vt_istream_c
.globl vt_istream_w
.globl vt_istream_g
.globl vt_ostream_c
.globl vt_ostream_w
.globl vt_ostream_g
.globl vt_iostream_c
.globl vt_iostream_w
.globl vt_iostream_g
.globl vt_num_get_c
.globl vt_num_get_w
.globl vt_num_get_g
.globl vt_num_put_c
.globl vt_num_put_w
.globl vt_num_put_g
.globl vt_time_get_c
.globl vt_time_get_w
.globl vt_time_get_g
.globl vt_time_put_c
.globl vt_time_put_w
.globl vt_time_put_g
.globl vt_ctype_c
.globl vt_ctype_w
.globl vt_ctype_g
.globl vt_codecvt_w
.globl vt_codecvt_g
.globl vt_codecvt_c
.globl vt_codecvt_16
.globl vt_codecvt_32
.globl vt_codecvt_base
.globl vt_ctype_base
.globl vt_time_base
.globl vt_facet
.globl vt_locimp
.globl vt_facet_base
.globl vt_ios_base
.globl vt_filebuf_c
.globl vt_numpunct_c
.globl vt_collate_c
.globl vt_messages_c
.globl vt_moneypunct_c
.globl vt_moneypunct_intl_c
.globl vt_money_get_c
.globl vt_money_put_c
.globl vt_filebuf_w
.globl vt_numpunct_w
.globl vt_collate_w
.globl vt_messages_w
.globl vt_moneypunct_w
.globl vt_moneypunct_intl_w
.globl vt_money_get_w
.globl vt_money_put_w
.globl vt_filebuf_g
.globl vt_numpunct_g
.globl vt_collate_g
.globl vt_messages_g
.globl vt_moneypunct_g
.globl vt_moneypunct_intl_g
.globl vt_money_get_g
.globl vt_money_put_g
.globl vt_exception_0
.globl vt_exception_1
.globl vt_exception_2
.globl vt_exception_3
.globl vt_exception_4
.globl vt_exception_5
.globl vt_exception_6
.globl vt_exception_7
.globl vt_exception_8
.globl vt_exception_9
.globl vt_exception_10
.globl vt_exception_11
.globl vt_exception_12
.globl vt_exception_13
.globl vt_exception_14
.globl vt_exception_15
.globl vt_generic_category
.globl vt_iostream_category
.globl vt_system_category
.globl vt_future_category
.globl vt_exception_ptr
.globl bt_iostream_in_c
.globl bt_iostream_out_c
.globl bt_iostream_in_g
.globl bt_iostream_out_g
.globl bt_iostream_in_w
.globl bt_iostream_out_w
.globl bt_istream_c
.globl bt_istream_g
.globl bt_istream_w
.globl bt_ostream_c
.globl bt_ostream_g
.globl bt_ostream_w
.globl exception_classes
.globl id_codecvt_c
.globl sv_codecvt_c
.globl id_codecvt_g
.globl sv_codecvt_g
.globl id_codecvt_w
.globl sv_codecvt_w
.globl id_collate_c
.globl sv_collate_c
.globl id_collate_g
.globl sv_collate_g
.globl id_collate_w
.globl sv_collate_w
.globl id_ctype_c
.globl sv_ctype_c
.globl id_ctype_g
.globl sv_ctype_g
.globl id_ctype_w
.globl sv_ctype_w
.globl id_messages_c
.globl sv_messages_c
.globl id_messages_g
.globl sv_messages_g
.globl id_messages_w
.globl sv_messages_w
.globl id_money_get_c
.globl sv_money_get_c
.globl id_money_get_g
.globl sv_money_get_g
.globl id_money_get_w
.globl sv_money_get_w
.globl id_money_put_c
.globl sv_money_put_c
.globl id_money_put_g
.globl sv_money_put_g
.globl id_money_put_w
.globl sv_money_put_w
.globl id_moneypunct_intl_c
.globl sv_moneypunct_intl_c
.globl id_moneypunct_c
.globl sv_moneypunct_c
.globl id_moneypunct_intl_g
.globl sv_moneypunct_intl_g
.globl id_moneypunct_g
.globl sv_moneypunct_g
.globl id_moneypunct_intl_w
.globl sv_moneypunct_intl_w
.globl id_moneypunct_w
.globl sv_moneypunct_w
.globl id_num_get_c
.globl sv_num_get_c
.globl id_num_get_g
.globl sv_num_get_g
.globl id_num_get_w
.globl sv_num_get_w
.globl id_num_put_c
.globl sv_num_put_c
.globl id_num_put_g
.globl sv_num_put_g
.globl id_num_put_w
.globl sv_num_put_w
.globl id_numpunct_c
.globl sv_numpunct_c
.globl id_numpunct_g
.globl sv_numpunct_g
.globl id_numpunct_w
.globl sv_numpunct_w
.globl id_time_get_c
.globl sv_time_get_c
.globl id_time_get_g
.globl sv_time_get_g
.globl id_time_get_w
.globl sv_time_get_w
.globl id_time_put_c
.globl sv_time_put_c
.globl id_time_put_g
.globl sv_time_put_g
.globl id_time_put_w
.globl sv_time_put_w
.globl id_codecvt_16
.globl sv_codecvt_16
.globl id_codecvt_32
.globl sv_codecvt_32
.globl classic_list
.globl id_count
.globl ios_index
.globl init_count
.globl init_count_g
.globl init_count_w
.globl ios_sync
.globl cerr_c
.globl cin_c
.globl clog_c
.globl cout_c
.globl cerr_g
.globl cerr_w
.globl cin_g
.globl cin_w
.globl clog_g
.globl clog_w
.globl cout_g
.globl cout_w

# --- All with a compiler name are exported ---

.globl "??_7?$basic_streambuf@DU?$char_traits@D@std@@@std@@6B@"
.globl "??_7?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@6B@"
.globl "??_7?$basic_streambuf@GU?$char_traits@G@std@@@std@@6B@"
.globl "??_7?$basic_ios@DU?$char_traits@D@std@@@std@@6B@"
.globl "??_7?$basic_ios@_WU?$char_traits@_W@std@@@std@@6B@"
.globl "??_7?$basic_ios@GU?$char_traits@G@std@@@std@@6B@"
.globl "??_7?$basic_istream@DU?$char_traits@D@std@@@std@@6B@"
.globl "??_7?$basic_istream@_WU?$char_traits@_W@std@@@std@@6B@"
.globl "??_7?$basic_istream@GU?$char_traits@G@std@@@std@@6B@"
.globl "??_7?$basic_ostream@DU?$char_traits@D@std@@@std@@6B@"
.globl "??_7?$basic_ostream@_WU?$char_traits@_W@std@@@std@@6B@"
.globl "??_7?$basic_ostream@GU?$char_traits@G@std@@@std@@6B@"
.globl "??_7?$basic_iostream@DU?$char_traits@D@std@@@std@@6B@"
.globl "??_7?$basic_iostream@_WU?$char_traits@_W@std@@@std@@6B@"
.globl "??_7?$basic_iostream@GU?$char_traits@G@std@@@std@@6B@"
.globl "??_7?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@"
.globl "??_7?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@"
.globl "??_7?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@"
.globl "??_7?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@"
.globl "??_7?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@"
.globl "??_7?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@"
.globl "??_7?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@"
.globl "??_7?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@"
.globl "??_7?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@"
.globl "??_7?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@"
.globl "??_7?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@"
.globl "??_7?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@"
.globl "??_7?$ctype@D@std@@6B@"
.globl "??_7?$ctype@_W@std@@6B@"
.globl "??_7?$ctype@G@std@@6B@"
.globl "??_7?$codecvt@_WDU_Mbstatet@@@std@@6B@"
.globl "??_7?$codecvt@GDU_Mbstatet@@@std@@6B@"
.globl "??_7?$codecvt@DDU_Mbstatet@@@std@@6B@"
.globl "??_7?$codecvt@_SDU_Mbstatet@@@std@@6B@"
.globl "??_7?$codecvt@_UDU_Mbstatet@@@std@@6B@"
.globl "??_7codecvt_base@std@@6B@"
.globl "??_7ctype_base@std@@6B@"
.globl "??_7time_base@std@@6B@"
.globl "??_7facet@locale@std@@6B@"
.globl "??_7_Locimp@locale@std@@6B@"
.globl "??_7_Facet_base@std@@6B@"
.globl "??_7ios_base@std@@6B@"
.globl "??_8?$basic_iostream@DU?$char_traits@D@std@@@std@@7B?$basic_istream@DU?$char_traits@D@std@@@1@@"
.globl "??_8?$basic_iostream@DU?$char_traits@D@std@@@std@@7B?$basic_ostream@DU?$char_traits@D@std@@@1@@"
.globl "??_8?$basic_iostream@GU?$char_traits@G@std@@@std@@7B?$basic_istream@GU?$char_traits@G@std@@@1@@"
.globl "??_8?$basic_iostream@GU?$char_traits@G@std@@@std@@7B?$basic_ostream@GU?$char_traits@G@std@@@1@@"
.globl "??_8?$basic_iostream@_WU?$char_traits@_W@std@@@std@@7B?$basic_istream@_WU?$char_traits@_W@std@@@1@@"
.globl "??_8?$basic_iostream@_WU?$char_traits@_W@std@@@std@@7B?$basic_ostream@_WU?$char_traits@_W@std@@@1@@"
.globl "??_8?$basic_istream@DU?$char_traits@D@std@@@std@@7B@"
.globl "??_8?$basic_istream@GU?$char_traits@G@std@@@std@@7B@"
.globl "??_8?$basic_istream@_WU?$char_traits@_W@std@@@std@@7B@"
.globl "??_8?$basic_ostream@DU?$char_traits@D@std@@@std@@7B@"
.globl "??_8?$basic_ostream@GU?$char_traits@G@std@@@std@@7B@"
.globl "??_8?$basic_ostream@_WU?$char_traits@_W@std@@@std@@7B@"
.globl "_Hugeval"
.globl "_Inf"
.globl "_LInf"
.globl "_Nan"
.globl "_LNan"
.globl "_Snan"
.globl "_LSnan"
.globl "_Denorm"
.globl "_LDenorm"
.globl "_FInf"
.globl "_FNan"
.globl "_FSnan"
.globl "_FDenorm"
.globl "?_BADOFF@std@@3_JB"
.globl "?table_size@?$ctype@D@std@@2_KB"
.globl "?_Src@?1??_Getffld@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@DU?$char_traits@D@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB"
.globl "?_Src@?1??_Getffld@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@GU?$char_traits@G@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB"
.globl "?_Src@?1??_Getffld@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB"
.globl "?_Src@?1??_Getffldx@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@DU?$char_traits@D@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB"
.globl "?_Src@?1??_Getffldx@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@GU?$char_traits@G@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB"
.globl "?_Src@?1??_Getffldx@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB"
.globl "?_Src@?1??_Getifld@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@DU?$char_traits@D@std@@@3@1HAEBVlocale@3@@Z@4QBDB"
.globl "?_Src@?1??_Getifld@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@GU?$char_traits@G@std@@@3@1HAEBVlocale@3@@Z@4QBDB"
.globl "?_Src@?1??_Getifld@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@3@1HAEBVlocale@3@@Z@4QBDB"
.globl "?intl@?$moneypunct@D$00@std@@2_NB"
.globl "?intl@?$moneypunct@D$0A@@std@@2_NB"
.globl "?intl@?$moneypunct@G$00@std@@2_NB"
.globl "?intl@?$moneypunct@G$0A@@std@@2_NB"
.globl "?intl@?$moneypunct@_W$00@std@@2_NB"
.globl "?intl@?$moneypunct@_W$0A@@std@@2_NB"
.globl "?id@?$codecvt@DDU_Mbstatet@@@std@@2V0locale@2@A"
.globl "?id@?$codecvt@GDU_Mbstatet@@@std@@2V0locale@2@A"
.globl "?id@?$codecvt@_WDU_Mbstatet@@@std@@2V0locale@2@A"
.globl "?id@?$collate@D@std@@2V0locale@2@A"
.globl "?id@?$collate@G@std@@2V0locale@2@A"
.globl "?id@?$collate@_W@std@@2V0locale@2@A"
.globl "?id@?$ctype@D@std@@2V0locale@2@A"
.globl "?id@?$ctype@G@std@@2V0locale@2@A"
.globl "?id@?$ctype@_W@std@@2V0locale@2@A"
.globl "?id@?$messages@D@std@@2V0locale@2@A"
.globl "?id@?$messages@G@std@@2V0locale@2@A"
.globl "?id@?$messages@_W@std@@2V0locale@2@A"
.globl "?id@?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$moneypunct@D$00@std@@2V0locale@2@A"
.globl "?id@?$moneypunct@D$0A@@std@@2V0locale@2@A"
.globl "?id@?$moneypunct@G$00@std@@2V0locale@2@A"
.globl "?id@?$moneypunct@G$0A@@std@@2V0locale@2@A"
.globl "?id@?$moneypunct@_W$00@std@@2V0locale@2@A"
.globl "?id@?$moneypunct@_W$0A@@std@@2V0locale@2@A"
.globl "?id@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$numpunct@D@std@@2V0locale@2@A"
.globl "?id@?$numpunct@G@std@@2V0locale@2@A"
.globl "?id@?$numpunct@_W@std@@2V0locale@2@A"
.globl "?id@?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A"
.globl "?id@?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A"
.globl "?_Clocptr@_Locimp@locale@std@@0PEAV123@EA"
.globl "?_Raise_handler@std@@3P6AXAEBVexception@stdext@@@ZEA"
.globl "?_Ptr_cerr@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA"
.globl "?_Ptr_cin@std@@3PEAV?$basic_istream@DU?$char_traits@D@std@@@1@EA"
.globl "?_Ptr_clog@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA"
.globl "?_Ptr_cout@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA"
.globl "?_Ptr_wcerr@std@@3PEAV?$basic_ostream@GU?$char_traits@G@std@@@1@EA"
.globl "?_Ptr_wcerr@std@@3PEAV?$basic_ostream@_WU?$char_traits@_W@std@@@1@EA"
.globl "?_Ptr_wcin@std@@3PEAV?$basic_istream@GU?$char_traits@G@std@@@1@EA"
.globl "?_Ptr_wcin@std@@3PEAV?$basic_istream@_WU?$char_traits@_W@std@@@1@EA"
.globl "?_Ptr_wclog@std@@3PEAV?$basic_ostream@GU?$char_traits@G@std@@@1@EA"
.globl "?_Ptr_wclog@std@@3PEAV?$basic_ostream@_WU?$char_traits@_W@std@@@1@EA"
.globl "?_Ptr_wcout@std@@3PEAV?$basic_ostream@GU?$char_traits@G@std@@@1@EA"
.globl "?_Ptr_wcout@std@@3PEAV?$basic_ostream@_WU?$char_traits@_W@std@@@1@EA"
.globl "?_Id_cnt@id@locale@std@@0HA"
.globl "?_Index@ios_base@std@@0HA"
.globl "?_Init_cnt@Init@ios_base@std@@0HA"
.globl "?_Init_cnt@_UShinit@std@@0HA"
.globl "?_Init_cnt@_Winit@std@@0HA"
.globl "?_Sync@ios_base@std@@0_NA"
.globl "?cerr@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A"
.globl "?cin@std@@3V?$basic_istream@DU?$char_traits@D@std@@@1@A"
.globl "?clog@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A"
.globl "?cout@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A"
.globl "?wcerr@std@@3V?$basic_ostream@GU?$char_traits@G@std@@@1@A"
.globl "?wcerr@std@@3V?$basic_ostream@_WU?$char_traits@_W@std@@@1@A"
.globl "?wcin@std@@3V?$basic_istream@GU?$char_traits@G@std@@@1@A"
.globl "?wcin@std@@3V?$basic_istream@_WU?$char_traits@_W@std@@@1@A"
.globl "?wclog@std@@3V?$basic_ostream@GU?$char_traits@G@std@@@1@A"
.globl "?wclog@std@@3V?$basic_ostream@_WU?$char_traits@_W@std@@@1@A"
.globl "?wcout@std@@3V?$basic_ostream@GU?$char_traits@G@std@@@1@A"
.globl "?wcout@std@@3V?$basic_ostream@_WU?$char_traits@_W@std@@@1@A"

.section .drectve,"yn"
.ascii " -export:\"??_7?$basic_streambuf@DU?$char_traits@D@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_streambuf@_WU?$char_traits@_W@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_streambuf@GU?$char_traits@G@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_ios@DU?$char_traits@D@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_ios@_WU?$char_traits@_W@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_ios@GU?$char_traits@G@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_istream@DU?$char_traits@D@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_istream@_WU?$char_traits@_W@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_istream@GU?$char_traits@G@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_ostream@DU?$char_traits@D@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_ostream@_WU?$char_traits@_W@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_ostream@GU?$char_traits@G@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_iostream@DU?$char_traits@D@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_iostream@_WU?$char_traits@_W@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$basic_iostream@GU?$char_traits@G@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@6B@\",data"
.ascii " -export:\"??_7?$ctype@D@std@@6B@\",data"
.ascii " -export:\"??_7?$ctype@_W@std@@6B@\",data"
.ascii " -export:\"??_7?$ctype@G@std@@6B@\",data"
.ascii " -export:\"??_7?$codecvt@_WDU_Mbstatet@@@std@@6B@\",data"
.ascii " -export:\"??_7?$codecvt@GDU_Mbstatet@@@std@@6B@\",data"
.ascii " -export:\"??_7?$codecvt@DDU_Mbstatet@@@std@@6B@\",data"
.ascii " -export:\"??_7?$codecvt@_SDU_Mbstatet@@@std@@6B@\",data"
.ascii " -export:\"??_7?$codecvt@_UDU_Mbstatet@@@std@@6B@\",data"
.ascii " -export:\"??_7codecvt_base@std@@6B@\",data"
.ascii " -export:\"??_7ctype_base@std@@6B@\",data"
.ascii " -export:\"??_7time_base@std@@6B@\",data"
.ascii " -export:\"??_7facet@locale@std@@6B@\",data"
.ascii " -export:\"??_7_Locimp@locale@std@@6B@\",data"
.ascii " -export:\"??_7_Facet_base@std@@6B@\",data"
.ascii " -export:\"??_7ios_base@std@@6B@\",data"
.ascii " -export:\"??_8?$basic_iostream@DU?$char_traits@D@std@@@std@@7B?$basic_istream@DU?$char_traits@D@std@@@1@@\",data"
.ascii " -export:\"??_8?$basic_iostream@DU?$char_traits@D@std@@@std@@7B?$basic_ostream@DU?$char_traits@D@std@@@1@@\",data"
.ascii " -export:\"??_8?$basic_iostream@GU?$char_traits@G@std@@@std@@7B?$basic_istream@GU?$char_traits@G@std@@@1@@\",data"
.ascii " -export:\"??_8?$basic_iostream@GU?$char_traits@G@std@@@std@@7B?$basic_ostream@GU?$char_traits@G@std@@@1@@\",data"
.ascii " -export:\"??_8?$basic_iostream@_WU?$char_traits@_W@std@@@std@@7B?$basic_istream@_WU?$char_traits@_W@std@@@1@@\",data"
.ascii " -export:\"??_8?$basic_iostream@_WU?$char_traits@_W@std@@@std@@7B?$basic_ostream@_WU?$char_traits@_W@std@@@1@@\",data"
.ascii " -export:\"??_8?$basic_istream@DU?$char_traits@D@std@@@std@@7B@\",data"
.ascii " -export:\"??_8?$basic_istream@GU?$char_traits@G@std@@@std@@7B@\",data"
.ascii " -export:\"??_8?$basic_istream@_WU?$char_traits@_W@std@@@std@@7B@\",data"
.ascii " -export:\"??_8?$basic_ostream@DU?$char_traits@D@std@@@std@@7B@\",data"
.ascii " -export:\"??_8?$basic_ostream@GU?$char_traits@G@std@@@std@@7B@\",data"
.ascii " -export:\"??_8?$basic_ostream@_WU?$char_traits@_W@std@@@std@@7B@\",data"
.ascii " -export:\"_Hugeval\",data"
.ascii " -export:\"_Inf\",data"
.ascii " -export:\"_LInf\",data"
.ascii " -export:\"_Nan\",data"
.ascii " -export:\"_LNan\",data"
.ascii " -export:\"_Snan\",data"
.ascii " -export:\"_LSnan\",data"
.ascii " -export:\"_Denorm\",data"
.ascii " -export:\"_LDenorm\",data"
.ascii " -export:\"_FInf\",data"
.ascii " -export:\"_FNan\",data"
.ascii " -export:\"_FSnan\",data"
.ascii " -export:\"_FDenorm\",data"
.ascii " -export:\"?_BADOFF@std@@3_JB\",data"
.ascii " -export:\"?table_size@?$ctype@D@std@@2_KB\",data"
.ascii " -export:\"?_Src@?1??_Getffld@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@DU?$char_traits@D@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB\",data"
.ascii " -export:\"?_Src@?1??_Getffld@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@GU?$char_traits@G@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB\",data"
.ascii " -export:\"?_Src@?1??_Getffld@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB\",data"
.ascii " -export:\"?_Src@?1??_Getffldx@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@DU?$char_traits@D@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB\",data"
.ascii " -export:\"?_Src@?1??_Getffldx@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@GU?$char_traits@G@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB\",data"
.ascii " -export:\"?_Src@?1??_Getffldx@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@3@1AEAVios_base@3@PEAH@Z@4QBDB\",data"
.ascii " -export:\"?_Src@?1??_Getifld@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@DU?$char_traits@D@std@@@3@1HAEBVlocale@3@@Z@4QBDB\",data"
.ascii " -export:\"?_Src@?1??_Getifld@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@GU?$char_traits@G@std@@@3@1HAEBVlocale@3@@Z@4QBDB\",data"
.ascii " -export:\"?_Src@?1??_Getifld@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@AEBAHPEADAEAV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@3@1HAEBVlocale@3@@Z@4QBDB\",data"
.ascii " -export:\"?intl@?$moneypunct@D$00@std@@2_NB\",data"
.ascii " -export:\"?intl@?$moneypunct@D$0A@@std@@2_NB\",data"
.ascii " -export:\"?intl@?$moneypunct@G$00@std@@2_NB\",data"
.ascii " -export:\"?intl@?$moneypunct@G$0A@@std@@2_NB\",data"
.ascii " -export:\"?intl@?$moneypunct@_W$00@std@@2_NB\",data"
.ascii " -export:\"?intl@?$moneypunct@_W$0A@@std@@2_NB\",data"
.ascii " -export:\"?id@?$codecvt@DDU_Mbstatet@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$codecvt@GDU_Mbstatet@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$codecvt@_WDU_Mbstatet@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$collate@D@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$collate@G@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$collate@_W@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$ctype@D@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$ctype@G@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$ctype@_W@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$messages@D@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$messages@G@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$messages@_W@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$money_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$money_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$money_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$money_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$money_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$money_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$moneypunct@D$00@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$moneypunct@D$0A@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$moneypunct@G$00@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$moneypunct@G$0A@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$moneypunct@_W$00@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$moneypunct@_W$0A@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$num_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$num_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$num_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$num_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$num_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$num_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$numpunct@D@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$numpunct@G@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$numpunct@_W@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$time_get@DV?$istreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$time_get@GV?$istreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$time_get@_WV?$istreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$time_put@DV?$ostreambuf_iterator@DU?$char_traits@D@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$time_put@GV?$ostreambuf_iterator@GU?$char_traits@G@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?id@?$time_put@_WV?$ostreambuf_iterator@_WU?$char_traits@_W@std@@@std@@@std@@2V0locale@2@A\",data"
.ascii " -export:\"?_Clocptr@_Locimp@locale@std@@0PEAV123@EA\",data"
.ascii " -export:\"?_Raise_handler@std@@3P6AXAEBVexception@stdext@@@ZEA\",data"
.ascii " -export:\"?_Ptr_cerr@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_cin@std@@3PEAV?$basic_istream@DU?$char_traits@D@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_clog@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_cout@std@@3PEAV?$basic_ostream@DU?$char_traits@D@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_wcerr@std@@3PEAV?$basic_ostream@GU?$char_traits@G@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_wcerr@std@@3PEAV?$basic_ostream@_WU?$char_traits@_W@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_wcin@std@@3PEAV?$basic_istream@GU?$char_traits@G@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_wcin@std@@3PEAV?$basic_istream@_WU?$char_traits@_W@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_wclog@std@@3PEAV?$basic_ostream@GU?$char_traits@G@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_wclog@std@@3PEAV?$basic_ostream@_WU?$char_traits@_W@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_wcout@std@@3PEAV?$basic_ostream@GU?$char_traits@G@std@@@1@EA\",data"
.ascii " -export:\"?_Ptr_wcout@std@@3PEAV?$basic_ostream@_WU?$char_traits@_W@std@@@1@EA\",data"
.ascii " -export:\"?_Id_cnt@id@locale@std@@0HA\",data"
.ascii " -export:\"?_Index@ios_base@std@@0HA\",data"
.ascii " -export:\"?_Init_cnt@Init@ios_base@std@@0HA\",data"
.ascii " -export:\"?_Init_cnt@_UShinit@std@@0HA\",data"
.ascii " -export:\"?_Init_cnt@_Winit@std@@0HA\",data"
.ascii " -export:\"?_Sync@ios_base@std@@0_NA\",data"
.ascii " -export:\"?cerr@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A\",data"
.ascii " -export:\"?cin@std@@3V?$basic_istream@DU?$char_traits@D@std@@@1@A\",data"
.ascii " -export:\"?clog@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A\",data"
.ascii " -export:\"?cout@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A\",data"
.ascii " -export:\"?wcerr@std@@3V?$basic_ostream@GU?$char_traits@G@std@@@1@A\",data"
.ascii " -export:\"?wcerr@std@@3V?$basic_ostream@_WU?$char_traits@_W@std@@@1@A\",data"
.ascii " -export:\"?wcin@std@@3V?$basic_istream@GU?$char_traits@G@std@@@1@A\",data"
.ascii " -export:\"?wcin@std@@3V?$basic_istream@_WU?$char_traits@_W@std@@@1@A\",data"
.ascii " -export:\"?wclog@std@@3V?$basic_ostream@GU?$char_traits@G@std@@@1@A\",data"
.ascii " -export:\"?wclog@std@@3V?$basic_ostream@_WU?$char_traits@_W@std@@@1@A\",data"
.ascii " -export:\"?wcout@std@@3V?$basic_ostream@GU?$char_traits@G@std@@@1@A\",data"
.ascii " -export:\"?wcout@std@@3V?$basic_ostream@_WU?$char_traits@_W@std@@@1@A\",data"
.text
