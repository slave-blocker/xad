//! The only FFI boundary. One CPU light-mode VM owned by the caller.
//! No JIT, background workers, dataset generation or nonce search.
use crate::{Error, Hash, Result};
use std::ffi::{c_int, c_void};
use std::ptr::{NonNull, null_mut};

unsafe extern "C" {
    fn randomx_alloc_cache(flags: c_int) -> *mut c_void;
    fn randomx_init_cache(cache: *mut c_void, key: *const u8, size: usize);
    fn randomx_create_vm(flags: c_int, cache: *mut c_void, dataset: *mut c_void) -> *mut c_void;
    fn randomx_vm_set_cache(vm: *mut c_void, cache: *mut c_void);
    fn randomx_calculate_hash(vm: *mut c_void, input: *const u8, size: usize, output: *mut u8);
    fn randomx_destroy_vm(vm: *mut c_void);
    fn randomx_release_cache(cache: *mut c_void);
}

struct Cache(NonNull<c_void>);

impl Drop for Cache {
    fn drop(&mut self) {
        // SAFETY: the cache has a single owner and outlives its VM.
        unsafe { randomx_release_cache(self.0.as_ptr()) };
    }
}

pub struct RandomX {
    vm: NonNull<c_void>,
    cache: Cache,
    native_seed: Vec<u8>,
    parent_seed: Option<Hash>,
}

impl RandomX {
    pub fn new() -> Result<Self> {
        Self::with_seed(b"XAD/dev/1/tickets")
    }

    fn with_seed(seed: &[u8]) -> Result<Self> {
        // SAFETY: default flags request a light VM without a dataset. The
        // seed slice is valid during initialization. Drop frees the cache on
        // VM allocation failure as well as after successful use.
        unsafe {
            let cache = Cache(
                NonNull::new(randomx_alloc_cache(0))
                    .ok_or(Error("RandomX cache allocation failed"))?,
            );
            randomx_init_cache(cache.0.as_ptr(), seed.as_ptr(), seed.len());
            let vm = NonNull::new(randomx_create_vm(0, cache.0.as_ptr(), null_mut()))
                .ok_or(Error("RandomX VM allocation failed"))?;
            Ok(Self {
                vm,
                cache,
                native_seed: seed.to_vec(),
                parent_seed: None,
            })
        }
    }

    pub fn digest(&mut self, input: &[u8]) -> Hash {
        self.work(None, input)
    }

    /// Keep a single light cache. Restore the native key on the next solo
    /// job, even when replay switches modes in the middle of a strand.
    pub(crate) fn work(&mut self, parent: Option<Hash>, input: &[u8]) -> Hash {
        if parent != self.parent_seed {
            let key = parent
                .as_ref()
                .map_or(self.native_seed.as_slice(), Hash::as_slice);
            // SAFETY: this VM exclusively owns the initialized light cache.
            // RandomX requires rebinding it after a key change.
            unsafe {
                randomx_init_cache(self.cache.0.as_ptr(), key.as_ptr(), key.len());
                randomx_vm_set_cache(self.vm.as_ptr(), self.cache.0.as_ptr());
            }
            self.parent_seed = parent;
        }
        let mut output = [0; 32];
        // SAFETY: &mut self grants exclusive VM access, the input is live,
        // and RandomX writes RANDOMX_HASH_SIZE (32) bytes.
        unsafe {
            randomx_calculate_hash(
                self.vm.as_ptr(),
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
            );
        }
        output
    }
}

impl Drop for RandomX {
    fn drop(&mut self) {
        // SAFETY: only a fully constructed, uniquely owned VM reaches Drop.
        unsafe { randomx_destroy_vm(self.vm.as_ptr()) };
    }
}
