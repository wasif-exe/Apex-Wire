use core::ptr::NonNull;

pub struct HugePageBuffer<T> {
    ptr: NonNull<T>,
    capacity: usize,
}

impl<T> HugePageBuffer<T> {
    pub fn new(capacity: usize) -> Result<Self, &'static str> {
        let size = capacity * core::mem::size_of::<T>();
        // SAFETY: mmap allocates anonymous 2MB hugepage memory directly from the Linux kernel
        let ptr = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_HUGETLB | libc::MAP_POPULATE,
                -1,
                0,
            )
        };

        if ptr == libc::MAP_FAILED {
            return Err("Failed to allocate 2MB HugePage: verify vm.nr_hugepages");
        }

        // SAFETY: ptr is non-null and confirmed valid from mmap
        unsafe {
            libc::madvise(ptr, size, libc::MADV_WILLNEED);
        }

        Ok(Self {
            ptr: NonNull::new(ptr as *mut T).unwrap(),
            capacity,
        })
    }

    #[inline(always)]
    pub fn as_slice_mut(&mut self) -> &mut [T] {
        // SAFETY: memory is valid, populated, and bounds-checked to capacity
        unsafe { core::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.capacity) }
    }

    #[inline(always)]
    pub fn as_slice(&self) -> &[T] {
        // SAFETY: memory is valid, populated, and bounds-checked to capacity
        unsafe { core::slice::from_raw_parts(self.ptr.as_ptr(), self.capacity) }
    }
}

impl<T> Drop for HugePageBuffer<T> {
    fn drop(&mut self) {
        let size = self.capacity * core::mem::size_of::<T>();
        // SAFETY: munmap releases the pre-allocated hugepage memory
        unsafe {
            libc::munmap(self.ptr.as_ptr() as *mut libc::c_void, size);
        }
    }
}
