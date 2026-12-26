import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { dirname, resolve } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const BUILD_SCRIPT = resolve(SCRIPT_DIR, 'build-gpui-wasm-examples.sh');
const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;

function runBashHelper(expr, envOverrides = {}) {
  const env = { ...process.env };
  delete env.CARGO_TARGET_DIR;
  Object.assign(env, envOverrides);
  return execFileSync('bash', ['-c', `source "$1"; shift; ${expr}`, '_', BUILD_SCRIPT], {
    env,
    encoding: 'utf8',
  }).trimEnd();
}

function extractBootModuleBody(slug = 'counter', title = 'Counter Demo') {
  const html = execFileSync(
    'bash',
    ['-c', 'source "$1"; render_host_html "$2" "$3"', '_', BUILD_SCRIPT, slug, title],
    { encoding: 'utf8' },
  );
  const match = html.match(/<script type="module">([\s\S]*?)<\/script>/);
  assert.ok(match, 'rendered host HTML must contain a <script type="module"> block');
  const scriptSource = match[1];
  assert.match(scriptSource, /import init from '\.\/app\.js';/);
  return scriptSource.replace(/^\s*import init from '\.\/app\.js';\s*$/m, '');
}

function createBootHarness() {
  const messages = [];
  const listeners = new Map();
  const rafQueue = [];
  const timers = [];
  const observers = [];
  let hasCanvas = false;

  const classes = new Set();
  const bootEl = {
    innerHTML: '',
    removed: false,
    classList: {
      add: (cls) => classes.add(cls),
      contains: (cls) => classes.has(cls),
    },
    remove: () => {
      bootEl.removed = true;
    },
  };
  const subEl = { textContent: '' };

  const document = {
    body: { nodeName: 'BODY' },
    getElementById: (id) => {
      if (id === 'draki-boot') return bootEl;
      if (id === 'draki-boot-sub') return subEl;
      return null;
    },
    querySelector: (selector) => (selector === 'canvas' && hasCanvas ? { tagName: 'CANVAS' } : null),
  };

  const window = {
    parent: {
      postMessage: (payload, targetOrigin) => {
        messages.push({ payload, targetOrigin });
      },
    },
    addEventListener: (type, fn) => {
      if (!listeners.has(type)) listeners.set(type, []);
      listeners.get(type).push(fn);
    },
  };

  class StubMutationObserver {
    constructor(cb) {
      this.cb = cb;
      this.connected = false;
      this.disconnectCount = 0;
      observers.push(this);
    }
    observe() {
      this.connected = true;
    }
    disconnect() {
      this.connected = false;
      this.disconnectCount += 1;
    }
    trigger() {
      if (this.connected) this.cb();
    }
  }

  const requestAnimationFrame = (cb) => {
    rafQueue.push(cb);
    return rafQueue.length;
  };

  const setTimeoutStub = (cb, ms) => {
    timers.push({ cb, ms });
    return timers.length;
  };

  const insertCanvas = () => {
    hasCanvas = true;
    for (const obs of observers) obs.trigger();
  };

  const dispatchWindowEvent = (type, event) => {
    for (const fn of listeners.get(type) ?? []) {
      fn(event);
    }
  };

  const flushRafAll = () => {
    while (rafQueue.length > 0) {
      const batch = rafQueue.splice(0, rafQueue.length);
      for (const cb of batch) cb();
    }
  };

  const flushTimers = () => {
    const pending = timers.splice(0, timers.length);
    for (const t of pending) t.cb();
  };

  const runBoot = (initFn, slug = 'counter', title = 'Counter Demo') => {
    const body = extractBootModuleBody(slug, title);
    const runner = new AsyncFunction(
      'init',
      'document',
      'window',
      'MutationObserver',
      'requestAnimationFrame',
      'setTimeout',
      body,
    );
    return runner(
      initFn,
      document,
      window,
      StubMutationObserver,
      requestAnimationFrame,
      setTimeoutStub,
    );
  };

  return {
    bootEl,
    subEl,
    messages,
    observers,
    insertCanvas,
    dispatchWindowEvent,
    flushRafAll,
    flushTimers,
    runBoot,
  };
}

test('resolve_profile_dir maps Cargo built-in and custom profiles accurately', () => {
  const cases = [
    ['dev', 'debug'],
    ['test', 'debug'],
    ['bench', 'release'],
    ['release', 'release'],
    ['wasm-release', 'wasm-release'],
    ['custom-opt', 'custom-opt'],
  ];
  for (const [profile, expected] of cases) {
    assert.equal(
      runBashHelper(`resolve_profile_dir "${profile}"`),
      expected,
      `profile "${profile}" should map to "${expected}"`,
    );
  }
});

test('resolve_target_dir defaults to $ROOT_DIR/target and honors custom CARGO_TARGET_DIR', () => {
  assert.equal(
    runBashHelper('resolve_target_dir "/workspace/uni-ui"'),
    '/workspace/uni-ui/target',
  );
  assert.equal(
    runBashHelper('resolve_target_dir "/workspace/uni-ui"', {
      CARGO_TARGET_DIR: '/custom/cargo-target',
    }),
    '/custom/cargo-target',
  );

  // Verify composed binary and wasm artifact paths with custom CARGO_TARGET_DIR + dev profile.
  const combined = runBashHelper(
    't="$(resolve_target_dir "/workspace/uni-ui")"; p="$(resolve_profile_dir "dev")"; printf "%s|%s\\n" "$t/debug/draki" "$t/wasm32-unknown-unknown/$p"',
    { CARGO_TARGET_DIR: '/custom/cargo-target' },
  );
  assert.equal(
    combined,
    '/custom/cargo-target/debug/draki|/custom/cargo-target/wasm32-unknown-unknown/debug',
  );
});

test('boot script deduplicates double notifyReady from MutationObserver and post-init canvas check', async () => {
  const h = createBootHarness();

  await h.runBoot(async () => {
    // Canvas mounts during init(): triggers MutationObserver rAF AND post-await init() rAF.
    h.insertCanvas();
  });

  h.flushRafAll();
  h.flushTimers();

  assert.equal(h.messages.length, 1);
  assert.deepEqual(h.messages[0].payload, { type: 'draki-wasm-ready', slug: 'counter' });
  assert.equal(h.bootEl.classList.contains('hidden'), true);
  assert.equal(h.bootEl.removed, true);
  assert.equal(h.observers[0].connected, false);
  assert.ok(h.observers[0].disconnectCount >= 1);
});

test('boot script reports unhandledrejection after canvas mount but before notifyReady settles', async () => {
  const h = createBootHarness();

  await h.runBoot(async () => {
    h.insertCanvas();
  });

  // Async WebGPU/WebGL2 rejection arrives after <canvas> exists but before rAF calls notifyReady().
  h.dispatchWindowEvent('unhandledrejection', {
    reason: new Error('WebGPU <adapter> & context failed > 0'),
  });

  // Pending notifyReady() frames must be ignored once settled by error.
  h.flushRafAll();
  h.flushTimers();

  assert.equal(h.messages.length, 1);
  assert.deepEqual(h.messages[0].payload, {
    type: 'draki-wasm-error',
    slug: 'counter',
    message: 'WebGPU <adapter> & context failed > 0',
  });
  assert.match(h.bootEl.innerHTML, /WebGPU &lt;adapter&gt; &amp; context failed &gt; 0/);
  assert.doesNotMatch(h.bootEl.innerHTML, /<adapter>/);
  assert.equal(h.bootEl.classList.contains('hidden'), false);
  assert.equal(h.bootEl.removed, false);
  assert.equal(h.observers[0].connected, false);
});

test('boot script reports error before settle with HTML escaping and ignores later errors/ready', async () => {
  const h = createBootHarness();

  await h.runBoot(async () => {
    h.insertCanvas();
  });

  h.dispatchWindowEvent('error', {
    error: new Error('Shader <compile> & link > limit'),
  });
  h.dispatchWindowEvent('unhandledrejection', {
    reason: new Error('Secondary rejection must be ignored'),
  });
  h.flushRafAll();

  assert.equal(h.messages.length, 1);
  assert.deepEqual(h.messages[0].payload, {
    type: 'draki-wasm-error',
    slug: 'counter',
    message: 'Shader <compile> & link > limit',
  });
  assert.match(h.bootEl.innerHTML, /Shader &lt;compile&gt; &amp; link &gt; limit/);
  assert.doesNotMatch(h.bootEl.innerHTML, /<compile>/);
});

test('boot script ignores error and unhandledrejection after settled ready', async () => {
  const h = createBootHarness();

  await h.runBoot(async () => {
    h.insertCanvas();
  });
  h.flushRafAll();
  h.flushTimers();

  const innerBefore = h.bootEl.innerHTML;
  h.dispatchWindowEvent('error', { error: new Error('Late runtime error') });
  h.dispatchWindowEvent('unhandledrejection', { reason: new Error('Late async rejection') });

  assert.equal(h.messages.length, 1);
  assert.deepEqual(h.messages[0].payload, { type: 'draki-wasm-ready', slug: 'counter' });
  assert.equal(h.bootEl.innerHTML, innerBefore);
});

test('boot script surfaces init() rejection once and disconnects observer', async () => {
  const h = createBootHarness();

  await h.runBoot(async () => {
    throw new Error('WASM <instantiate> & decode failed');
  });
  h.flushRafAll();

  assert.equal(h.messages.length, 1);
  assert.deepEqual(h.messages[0].payload, {
    type: 'draki-wasm-error',
    slug: 'counter',
    message: 'WASM <instantiate> & decode failed',
  });
  assert.match(h.bootEl.innerHTML, /WASM &lt;instantiate&gt; &amp; decode failed/);
  assert.equal(h.observers[0].connected, false);
});
