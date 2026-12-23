import assert from "node:assert/strict";
import test from "node:test";
import { runAndroidSetup, setupBusy } from "./android-cloud-setup.ts";

const request = { kind: "cloud_account_confirmation" };
let unexpectedCalls = 0;
const unexpected = async () => { unexpectedCalls++; throw new Error("unexpected setup action"); };
test.afterEach(() => assert.equal(unexpectedCalls, 0));

test("a pending folder probe blocks competitors even after navigation until grant release", async () => {
  const probe = Promise.withResolvers<void>();
  const cleanup = Promise.withResolvers<void>();
  let mounted = true;
  let cancelled = 0;
  const attemptDrive = () => runAndroidSetup(unexpected, unexpected, unexpected, unexpected);
  const folder = runAndroidSetup(() => probe.promise, async () => mounted, unexpected, async () => {
    cancelled++;
    await cleanup.promise;
  });
  assert.ok(setupBusy());
  await attemptDrive();
  mounted = false;
  probe.reject(request);
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(cancelled, 1);
  await attemptDrive();
  assert.ok(setupBusy());
  cleanup.resolve();
  await folder;
  assert.equal(setupBusy(), false);
});

test("only the displayed account can be confirmed, including while Switch is in flight", async () => {
  const answer = Promise.withResolvers<boolean>();
  const confirm = Promise.withResolvers<void>();
  let switched = 0;
  const first = runAndroidSetup(async () => { throw request; }, () => answer.promise, async () => {
    switched++;
    await confirm.promise;
  }, unexpected);
  await new Promise((resolve) => setImmediate(resolve));
  await runAndroidSetup(unexpected, unexpected, unexpected, unexpected);
  answer.resolve(true);
  answer.resolve(false);
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(switched, 1);
  assert.ok(setupBusy());
  confirm.resolve();
  await first;
  assert.equal(setupBusy(), false);
});

test("failed switch releases the pending grant", async () => {
  let cancelled = false;
  await runAndroidSetup(async () => { throw request; }, async () => true,
    async () => { throw new Error("busy"); }, async () => { cancelled = true; });
  assert.ok(cancelled);
  assert.equal(setupBusy(), false);
});
