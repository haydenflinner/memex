// Types for the racer crate's wasm pkg (host/racer/pkg, the vite
// 'racer' alias resolves it; tsc can't see through the alias so the
// wasm-bindgen surface is declared here).
declare module 'racer/racer.js' {
    export class JulySim {
        constructor(ascii: string);
        /// Register a corridor view (masked raster + dist field);
        /// returns its index (1-based; 0 is the full track).
        add_view(codes: Int32Array, field: Float32Array): number;
        /// Arm a view (0 = full track).
        set_view(view: number): void;
        /// Route-zone codes per cell, for zone telemetry.
        set_zones(codes: Int32Array): void;
        /// One 120 Hz physics frame, call twice per render frame.
        /// Returns F_* flag bits (1 crash, 2 finish, 4 fell, 8 tick).
        frame(steer: number, pedal: number): number;
        reset(): void;
        /// The 19-float policy obs on the armed view.
        obs(): Float32Array;
        /// 35 floats: chassis then 4 wheels, each [x,y,z,qx,qy,qz,qw].
        poses(): Float32Array;
        /// [x,y,z, heading, speed, fwd, lat, yaw_rate, grip,
        ///  cell_x, cell_y, remaining_dist_cells, zone]
        telemetry(): Float32Array;
        cells(): Int32Array;
        /// [grid_w, grid_h, metres_per_cell]
        dims(): Float32Array;
        /// Remaining distance to finish, cells.
        rem(): number;
        /// 0 running; else the F_* flag that ended the run.
        ended(): number;
        free(): void;
    }
    const init: (input?: unknown) => Promise<unknown>;
    export default init;
}
declare module 'racer/racer_bg.wasm?url' {
    const url: string;
    export default url;
}
