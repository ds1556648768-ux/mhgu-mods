//! Shared by the em149 HD exporter and the actor's PartsDisp callback.
//! 81B6C458 selects rows of 82C58890 by break state and crystal phase.
//! Unswitched strips retain their original FMOD object group (0..9).
pub const FIRST_GROUP: u16 = 10;
pub const SWITCHED: [u32; 53] = [
    1, 2, 3, 4, 5, 6, 7,
    11, 15, 17, 18, 19, 20, 25, 26, 27, 28, 29, 30, 31,
    33, 38, 39, 40, 41, 50, 52, 59, 60, 61, 62, 64, 65,
    66, 67, 68, 69, 70, 71, 72, 73, 74, 75,
    76, 77, 78, 79, 80, 81, 82, 83, 84, 85,
];
