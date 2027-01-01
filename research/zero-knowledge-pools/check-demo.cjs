// Optional, dependency-free arithmetic and event tests for the offline page.
// A small DOM stub lets the actual inline calculator run without a browser.
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const assert = require("node:assert/strict");
const html = fs.readFileSync(path.join(__dirname, "demo.html"), "utf8");
const fields = {};
for (const [, id] of html.matchAll(/\bid="([^"]+)"/g)) {
    assert.ok(!fields[id]);
    fields[id] = { style: {}, dataset: {} };
}
const radio = { value: 1 };
let repaint;
fields.first.value = 250;
fields.next.value = 38;
fields.solos.value = 15;
const context = { document: {
    getElementById: name => fields[name],
    querySelector: () => radio,
    addEventListener(type, fn) {
        assert.equal(type, "input");
        repaint = fn;
    }
} };
const code = html.match(/<script>([\s\S]+)<\/script>/)[1];
vm.runInNewContext(code, context);
assert.equal(fields.decision.dataset.state, "uncertain");
assert.equal(fields.tight.textContent, "2,991");
assert.equal(fields.loose.textContent, "5,610");
assert.equal(fields.actual.textContent, 50);
assert.equal(fields.known.textContent, 0);
for (const [classes, loss] of [[1, 43660], [16, 2592], [296, 0]]) {
    radio.value = classes;
    let missed = 0;
    for (let x = 3; x <= 300; x++) {
        fields.first.value = x;
        repaint();
        const bound = context.offered(x, classes);
        assert.ok(x <= bound && bound <= 300);
        assert.equal(fields.known.textContent, 300 - bound);
        assert.equal(fields.actual.textContent, 300 - x);
        if (x === 250 && classes === 16) {
            assert.equal(fields.decision.dataset.state, "ok");
            assert.equal(fields.known.textContent, 38);
        }
        for (let y = 3; y <= 300; y++) {
            if (x + y <= 300 && bound + y > 300) missed++;
        }
    }
    assert.equal(missed, loss);
    assert.equal(fields.decision.dataset.state, "over");
}
for (let n = 1; n <= 16; n++) {
    fields.solos.value = n;
    repaint();
    const tight = (Math.min(8, n) * 373 + Math.max(0, n - 8)).toLocaleString("en-US");
    assert.equal(fields.tight.textContent, tight);
}
console.log("Demo passed all 298 first amounts at three resolutions and 16 ring counts.");
