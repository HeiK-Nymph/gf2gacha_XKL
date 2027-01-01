extern "C" {
    fn malloc(size: usize) -> *mut u8;
    fn free(ptr: *mut u8);
}

#[export_name = "?nothrow@std@@3Unothrow_t@1@B"]
pub static MSVC_NOTHROW: u8 = 0;

#[export_name = "??2@YAPEAX_KAEBUnothrow_t@std@@@Z"]
pub unsafe extern "C" fn msvc_new_nothrow(size: usize, _tag: *const u8) -> *mut u8 {
    malloc(size)
}

#[export_name = "??3@YAXPEAX_K@Z"]
pub unsafe extern "C" fn msvc_delete_sized(ptr: *mut u8, _size: usize) {
    free(ptr)
}

#[export_name = "??_U@YAPEAX_K@Z"]
pub unsafe extern "C" fn msvc_new_array(size: usize) -> *mut u8 {
    malloc(size)
}

#[export_name = "??_V@YAXPEAX@Z"]
pub unsafe extern "C" fn msvc_delete_array(ptr: *mut u8) {
    free(ptr)
}
