/// C++ `std::mt19937` (32-bit Mersenne Twister), including the libstdc++ seed loop.
pub struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    pub fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            let mut x = state[i - 1];
            x ^= x >> 30;
            x = x.wrapping_mul(1_812_433_253);
            x = x.wrapping_add(i as u32);
            state[i] = x;
        }
        Self { state, index: 624 }
    }

    pub fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            self.twist();
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    fn twist(&mut self) {
        for i in 0..624 {
            let x = (self.state[i] & 0x8000_0000) + (self.state[(i + 1) % 624] & 0x7fff_ffff);
            let mut x_a = x >> 1;
            if x % 2 != 0 {
                x_a ^= 0x9908_b0df;
            }
            self.state[i] = self.state[(i + 397) % 624] ^ x_a;
        }
        self.index = 0;
    }
}
