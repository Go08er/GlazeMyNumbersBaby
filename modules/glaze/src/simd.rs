//! Four numbers at a time. On WebAssembly its SIMD, elsewhere (the test bench) plain arrays.
#[cfg(target_arch = "wasm32")]
mod imp {
    use core::arch::wasm32::*;
    #[derive(Clone, Copy)]
    pub struct V(v128);
    #[derive(Clone, Copy)]
    pub struct M(v128);
    impl V {
        #[inline(always)]
        pub fn all(v: f32) -> V {
            V(f32x4_splat(v))
        }
        #[inline(always)]
        pub fn ramp(v: f32) -> V {
            V(f32x4(v, v + 1.0, v + 2.0, v + 3.0))
        }
        #[inline(always)]
        pub unsafe fn load(p: *const f32) -> V {
            V(unsafe { v128_load(p as *const v128) })
        }
        #[inline(always)]
        pub unsafe fn store(self, p: *mut f32) {
            unsafe { v128_store(p as *mut v128, self.0) }
        }
        #[inline(always)]
        pub fn add(self, o: V) -> V {
            V(f32x4_add(self.0, o.0))
        }
        #[inline(always)]
        pub fn sub(self, o: V) -> V {
            V(f32x4_sub(self.0, o.0))
        }
        #[inline(always)]
        pub fn mul(self, o: V) -> V {
            V(f32x4_mul(self.0, o.0))
        }
        #[inline(always)]
        pub fn div(self, o: V) -> V {
            V(f32x4_div(self.0, o.0))
        }
        #[inline(always)]
        pub fn min(self, o: V) -> V {
            V(f32x4_pmin(self.0, o.0))
        }
        #[inline(always)]
        pub fn max(self, o: V) -> V {
            V(f32x4_pmax(self.0, o.0))
        }
        #[inline(always)]
        pub fn abs(self) -> V {
            V(f32x4_abs(self.0))
        }
        #[inline(always)]
        pub fn sqrt(self) -> V {
            V(f32x4_sqrt(self.0))
        }
        #[inline(always)]
        pub fn below(self, o: V) -> M {
            M(f32x4_lt(self.0, o.0))
        }
        #[inline(always)]
        pub fn pick(m: M, a: V, b: V) -> V {
            V(v128_bitselect(a.0, b.0, m.0))
        }
        /// Red, green, blue, opacity (0 to 1, already multiplied) as four pixels.
        #[inline(always)]
        pub unsafe fn pixels(r: V, g: V, b: V, a: V, p: *mut u32) {
            let part = |v: V| {
                i32x4_trunc_sat_f32x4(f32x4_add(
                    f32x4_mul(
                        f32x4_pmin(f32x4_pmax(v.0, f32x4_splat(0.0)), f32x4_splat(1.0)),
                        f32x4_splat(255.0),
                    ),
                    f32x4_splat(0.5),
                ))
            };
            let all = v128_or(
                v128_or(part(r), i32x4_shl(part(g), 8)),
                v128_or(i32x4_shl(part(b), 16), i32x4_shl(part(a), 24)),
            );
            unsafe { v128_store(p as *mut v128, all) }
        }
    }
    impl M {
        #[inline(always)]
        pub fn any(self) -> bool {
            v128_any_true(self.0)
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
mod imp {
    #[derive(Clone, Copy)]
    pub struct V([f32; 4]);
    #[derive(Clone, Copy)]
    pub struct M([bool; 4]);
    macro_rules! two { ($($n:ident $f:expr),*) => { $(#[inline(always)] pub fn $n(self, o: V) -> V { let f = $f; V([f(self.0[0], o.0[0]), f(self.0[1], o.0[1]), f(self.0[2], o.0[2]), f(self.0[3], o.0[3])]) })* } }
    impl V {
        pub fn all(v: f32) -> V {
            V([v; 4])
        }
        pub fn ramp(v: f32) -> V {
            V([v, v + 1.0, v + 2.0, v + 3.0])
        }
        pub unsafe fn load(p: *const f32) -> V {
            V(unsafe { core::ptr::read_unaligned(p as *const [f32; 4]) })
        }
        pub unsafe fn store(self, p: *mut f32) {
            unsafe { core::ptr::write_unaligned(p as *mut [f32; 4], self.0) }
        }
        two!(add |a: f32, b: f32| a + b, sub |a: f32, b: f32| a - b, mul |a: f32, b: f32| a * b, div |a: f32, b: f32| a / b, min |a: f32, b: f32| a.min(b), max |a: f32, b: f32| a.max(b));
        pub fn abs(self) -> V {
            V(self.0.map(f32::abs))
        }
        pub fn sqrt(self) -> V {
            V(self.0.map(f32::sqrt))
        }
        pub fn below(self, o: V) -> M {
            M([
                self.0[0] < o.0[0],
                self.0[1] < o.0[1],
                self.0[2] < o.0[2],
                self.0[3] < o.0[3],
            ])
        }
        pub fn pick(m: M, a: V, b: V) -> V {
            let mut r = b.0;
            for k in 0..4 {
                if m.0[k] {
                    r[k] = a.0[k]
                }
            }
            V(r)
        }
        pub unsafe fn pixels(r: V, g: V, b: V, a: V, p: *mut u32) {
            let part = |v: f32| (v.max(0.0).min(1.0) * 255.0 + 0.5) as u32;
            for k in 0..4 {
                unsafe {
                    *p.add(k) =
                        part(r.0[k]) | part(g.0[k]) << 8 | part(b.0[k]) << 16 | part(a.0[k]) << 24
                }
            }
        }
    }
    impl M {
        pub fn any(self) -> bool {
            self.0.iter().any(|b| *b)
        }
    }
}
pub use imp::*;
impl V {
    #[inline(always)]
    pub fn unit(self) -> V {
        self.max(V::all(0.0)).min(V::all(1.0))
    }
    #[inline(always)]
    pub fn smooth(self) -> V {
        let t = self.unit();
        t.mul(t).mul(V::all(3.0).sub(t.add(t)))
    }
    #[inline(always)]
    pub fn times(self, k: f32) -> V {
        self.mul(V::all(k))
    }
    #[inline(always)]
    pub fn plus(self, k: f32) -> V {
        self.add(V::all(k))
    }
    /// From `a` to `b`, `self` of the way.
    #[inline(always)]
    pub fn mix(self, a: V, b: V) -> V {
        a.add(b.sub(a).mul(self))
    }
    /// 1 less this.
    #[inline(always)]
    pub fn rest(self) -> V {
        V::all(1.0).sub(self)
    }
}
