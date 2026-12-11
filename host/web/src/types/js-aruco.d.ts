declare module 'js-aruco' {
    export namespace AR {
        class Detector {
            grey: unknown;
            thres: unknown;
            binary: unknown;
            contours: unknown;
            candidates: { x: number; y: number }[][];
            detect(image: { width: number; height: number; data: ArrayLike<number> }): { id: number; corners: { x: number; y: number }[] }[];
            findCandidates(contours: unknown, minSize: number, epsilon: number, minLength: number): { x: number; y: number }[][];
            clockwiseCorners(candidates: { x: number; y: number }[][]): { x: number; y: number }[][];
            notTooNear(candidates: { x: number; y: number }[][], minDist: number): { x: number; y: number }[][];
            findMarkers(grey: unknown, candidates: { x: number; y: number }[][], warpSize: number): { id: number; corners: { x: number; y: number }[] }[];
        }
    }
    export const CV: {
        grayscale(image: unknown, out: unknown): void;
        adaptiveThreshold(grey: unknown, out: unknown, kernel: number, delta: number): void;
        findContours(thres: unknown, binary: unknown): unknown;
    };
    const aruco: { AR: { Detector: typeof AR.Detector }; CV: typeof CV };
    export default aruco;
}
