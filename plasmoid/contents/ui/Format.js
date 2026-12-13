// Formatting shared by the compact views and the popup. Matches the app's: whole percents in
// the panel, one decimal where there is room, and binary units for sizes and rates alike
// (KiB/s, MiB/s, GiB), stepping up at 1000 so a number never takes four digits.
.pragma library

const RATE_UNITS = ["B/s", "KiB/s", "MiB/s", "GiB/s"];

function rateParts(bytesPerSec) {
    const units = RATE_UNITS;
    let v = Math.max(0, bytesPerSec || 0);
    let u = 0;
    while (v >= 1000 && u < units.length - 1) {
        v /= 1024;
        u++;
    }
    const text = u === 0 || v >= 100 ? v.toFixed(0) : v.toFixed(1);
    return [text, units[u]];
}

function rate(bytesPerSec) {
    const p = rateParts(bytesPerSec);
    return p[0] + " " + p[1];
}

// Both directions in the larger one's unit, so they line up: ["12.4", "0.8", "MiB/s"].
function ratePair(down, up) {
    const units = RATE_UNITS;
    let big = Math.max(down || 0, up || 0);
    let u = 0;
    while (big >= 1000 && u < units.length - 1) {
        big /= 1024;
        u++;
    }
    const scale = Math.pow(1024, u);
    const fmt = v => {
        const x = Math.max(0, v || 0) / scale;
        return u === 0 || x >= 100 ? x.toFixed(0) : x.toFixed(1);
    };
    return [fmt(down), fmt(up), units[u]];
}

function bytes(n) {
    const units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let v = n || 0;
    let u = 0;
    while (v >= 1000 && u < units.length - 1) {
        v /= 1024;
        u++;
    }
    const text = u === 0 || v >= 100 || Math.abs(v - Math.round(v)) < 0.05 ? v.toFixed(0) : v.toFixed(1);
    return text + " " + units[u];
}

function percent(p) {
    return (p || 0).toFixed(0) + "%";
}

// "AMD Ryzen 9 7900X 12-Core Processor" → "Ryzen 9 7900X"
function cpuModel(name) {
    if (!name) {
        return "";
    }
    const words = name.split(" with ")[0].split(/\s+/);
    const out = [];
    for (const w0 of words) {
        if (w0 === "@") {
            break;
        }
        const w = w0.replace(/\(R\)$/, "").replace(/\(TM\)$/, "");
        if (["AMD", "Intel", "CPU", "Processor", ""].includes(w) || /-core$/i.test(w)) {
            continue;
        }
        out.push(w);
    }
    return out.length ? out.join(" ") : name.trim();
}

// "NVIDIA GeForce RTX 4070 Ti SUPER" → "RTX 4070 Ti Super"
function gpuModel(name) {
    if (!name) {
        return "";
    }
    const out = name.split(/\s+/)
        .filter(w => !["NVIDIA", "GeForce", "AMD", "Intel", "Intel(R)", ""].includes(w))
        .map(w => w === "SUPER" ? "Super" : w);
    return out.length ? out.join(" ") : name.trim();
}
