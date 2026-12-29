# The three memory resources of `msvcp140_1.dll`, each one with the description of its class.

.section .data,"dw"
.p2align 3
type_memory_resource: .quad type_info_table, 0
    .asciz ".?AVmemory_resource@pmr@std@@"
.p2align 3
type_identity_equal: .quad type_info_table, 0
    .asciz ".?AV_Identity_equal_resource@pmr@std@@"
.p2align 3
type_aligned: .quad type_info_table, 0
    .asciz ".?AV_Aligned_new_delete_resource_impl@pmr@std@@"
.p2align 3
type_unaligned: .quad type_info_table, 0
    .asciz ".?AV_Unaligned_new_delete_resource_impl@pmr@std@@"
.p2align 3
type_null: .quad type_info_table, 0
    .asciz ".?AV_Null_resource@?1??null_memory_resource@@YAPEAVmemory_resource@pmr@std@@XZ@"

.section .rdata,"dr"
.p2align 2
classes_memory_resource: .long 0, 0, 1
    .rva bases_memory_resource
bases_memory_resource: .rva base_memory_resource
base_memory_resource: .rva type_memory_resource
    .long 0, 0, -1, 0, 0x40
    .rva classes_memory_resource
classes_identity_equal: .long 0, 0, 2
    .rva bases_identity_equal
bases_identity_equal: .rva base_identity_equal, base_memory_resource
base_identity_equal: .rva type_identity_equal
    .long 1, 0, -1, 0, 0x40
    .rva classes_identity_equal

.macro resource name
.p2align 2
classes_\name: .long 0, 0, 3
    .rva bases_\name
bases_\name: .rva base_\name, base_identity_equal, base_memory_resource
base_\name: .rva type_\name
    .long 2, 0, -1, 0, 0x40
    .rva classes_\name
.p2align 3
described_\name: .long 1, 0, 0
    .rva type_\name, classes_\name, described_\name
    .quad described_\name
table_\name:
    .quad "@resource::destroy"
    .quad "@resource::allocate_\name"
    .quad "@resource::free_\name"
    .quad "@resource::is_equal"
.endm

resource aligned
resource unaligned
resource null

# The objects, which only have the table.
.p2align 3
.globl resource_objects
resource_objects: .quad table_aligned, table_unaligned, table_null

.text
