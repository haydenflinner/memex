import aruco from '../../web/node_modules/js-aruco/index.js';

class SmallMarkerDetector extends aruco.AR.Detector {
    detect(image) {
        aruco.CV.grayscale(image, this.grey);
        aruco.CV.adaptiveThreshold(this.grey, this.thres, 2, 7);
        this.contours = aruco.CV.findContours(this.thres, this.binary);
        this.candidates = this.findCandidates(this.contours, image.width * 0.03, 0.05, 6);
        this.candidates = this.clockwiseCorners(this.candidates);
        this.candidates = this.notTooNear(this.candidates, 10);
        return this.findMarkers(this.grey, this.candidates, 49);
    }
}

const detector = new SmallMarkerDetector();

window.ninaDetectYuv = function ninaDetectYuv(base64, width, height, seq) {
    const started = performance.now();
    try {
        const binary = atob(base64);
        const count = width * height;
        const data = new Uint8ClampedArray(count * 4);
        for (let i = 0, j = 0; i < count; i++, j += 4) {
            const y = binary.charCodeAt(i);
            data[j] = y;
            data[j + 1] = y;
            data[j + 2] = y;
            data[j + 3] = 255;
        }
        const found = detector.detect({ width, height, data }).map((marker) => ({
            id: marker.id,
            corners: marker.corners.map((p) => [Math.round(p.x), Math.round(p.y)]),
        }));
        window.AndroidReflex?.onMarkers(seq, JSON.stringify(found), Math.round((performance.now() - started) * 10) / 10);
    } catch (error) {
        window.AndroidReflex?.onError(seq, String(error?.message || error));
    }
};
window.__ninaArucoLoaded = true;
