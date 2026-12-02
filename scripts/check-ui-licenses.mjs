import assert from "node:assert/strict";

export async function checkLicenses(page) {
  const click = locator => locator.click();
  await page.getByRole("link", { name: "Настройки", exact: true }).first().click();
  const section = page.locator('section[aria-labelledby="licenses-title"]');
  await section.getByRole("heading", { name: "Лицензии и сторонние компоненты" }).waitFor();
  let requests = 0;
  const route = "**/legal/THIRD_PARTY_NOTICES.txt";
  await page.route(route, async request => { requests++; if (requests === 1) await request.fulfill({ status: 503, body: "fixture failure" }); else await request.continue(); });
  assert.equal(requests, 0);
  const details = section.locator("details").nth(1);
  await click(details.locator("summary"));
  await details.getByRole("alert").waitFor();
  await details.getByRole("button", { name: "Повторить", exact: true }).click();
  await details.locator("pre").filter({ hasText: "ZeDone third-party notices" }).waitFor();
  const text = await details.locator("pre").textContent();
  for (const value of ["cargo:automerge@", "npm:vue@", "maven:com.google.mlkit:"]) assert.ok(text.includes(value));
  await click(details.locator("summary"));
  await click(details.locator("summary"));
  assert.equal(requests, 2, "Reopening uses the already loaded static text");
  await page.unroute(route);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await page.getByRole("link", { name: "Пространства", exact: true }).first().click();
  console.log("Licenses: offline contents, failure/retry, close/reopen and layout passed.");
}
