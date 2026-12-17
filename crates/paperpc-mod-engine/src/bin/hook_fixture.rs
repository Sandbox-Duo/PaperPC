//! Alvo de teste do motor nativo: chama Sleep(100) 20 vezes.

extern "system" {
    fn Sleep(milliseconds: u32);
}

fn main() {
    for _ in 0..20 {
        unsafe {
            Sleep(100);
        }
    }
}
