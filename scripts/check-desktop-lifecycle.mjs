import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { resolve, dirname, basename } from "node:path";
import { chromium } from "playwright";

const root = resolve(import.meta.dir, "..");
const suffix = process.platform === "win32" ? ".exe" : "";
const binary = resolve(root, `target/debug/serve-shell${suffix}`);
const fixture = resolve(root, `target/debug/examples/shell-fixture${suffix}`);
const directory = await mkdtemp(resolve(tmpdir(), "zedone-lifecycle-"));
const cli = resolve(root, `target/debug/zedone-desktop${suffix}`);
const callCli = (...args) => Bun.spawnSync([cli, "--data-directory", directory, "--control", ...args], {cwd:root,stdout:"pipe",stderr:"pipe",timeout:15000});
let host, browser;
let serial = 30;
async function start() {
    host = Bun.spawn([binary,"--data-directory",directory],{cwd:root,stdin:"ignore",stdout:"pipe",stderr:"pipe"});
    const reader = host.stdout.getReader();
    let timer;
    const first = await Promise.race([reader.read(), new Promise((_,reject)=>{timer=setTimeout(()=>reject(new Error("Host readiness timeout")),15000);})]).finally(()=>clearTimeout(timer));
    const url = new TextDecoder().decode(first.value).trim();
    assert.match(url,/^http:\/\/127\.0\.0\.1:\d+$/);
    return url;
}
function control(action,...args) {
    const result=callCli(action,...args);
    assert.equal(result.exitCode,0,`Application ${action} failed`);
    return JSON.parse(result.stdout);
}
async function stop() {
    control("stop");
    assert.equal(await host.exited,0);
    assert.equal(await Bun.file(resolve(directory,"zedone.instance.json")).exists(),false);
    host=undefined;
}
try {
    const prepared=Bun.spawnSync([fixture,"--prepare",directory],{cwd:root,stdout:"pipe",stderr:"pipe"});
    assert.equal(prepared.exitCode,0);
    const session=JSON.parse(await readFile(resolve(directory,"local-session.json"),"utf8"));
    let url=await start();
    const command=async (operation,parameters)=>{
        const reply=await fetch(`${url}/v1/commands/${operation}`,{method:"POST",headers:{"content-type":"application/json",authorization:`Bearer ${session.key}`},body:JSON.stringify({id:Array(16).fill(serial++),operation,parameters})}).then(r=>r.json());
        assert.equal(reply.status,"ok",`Agent ${operation} failed`);
        return reply.result;
    };
    const space=randomBytes(16).toString("hex");
    await command("space.create",{space,name:"Process survives browser closure"});
    const paths=process.env.UI_BROWSER_PATHS?JSON.parse(process.env.UI_BROWSER_PATHS):[undefined];
    for (const [index,executablePath] of paths.entries()) {
        const profile=resolve(directory,`browser-profile-${index}`);
        browser=await chromium.launchPersistentContext(profile,{headless:true,executablePath});
        let page=await browser.newPage();
        await page.goto(url);
        await page.getByRole("heading",{name:"Доступ подтверждён",exact:true}).waitFor();
        await page.getByText("Process survives browser closure",{exact:true}).waitFor();
        const lostName=`Pending after host and browser restart ${index}`;
        const bodies=[];
        await page.route("**/v1/commands/space.create",async route=>{
            bodies.push(route.request().postData());
            assert.equal((await (await route.fetch()).json()).status,"ok");
            await route.abort();
        });
        await page.getByRole("button",{name:"Создать пространство",exact:true}).click();
        const dialog=page.getByRole("dialog");
        await dialog.getByRole("textbox").fill(lostName);
        await dialog.getByRole("button",{name:"Создать пространство",exact:true}).click();
        await dialog.getByRole("alert").filter({hasText:"Результат неизвестен"}).waitFor();
        assert.equal(bodies.length,3);assert.equal(new Set(bodies).size,1);
        const stored=await page.evaluate(()=>Object.fromEntries(Object.entries(localStorage)));
        assert.ok(!JSON.stringify(stored).includes(session.key));
        const originalUrl=url;
        await stop();url=await start();
        assert.equal(url,originalUrl,"Host restart changed the browser origin and detached pending intentions/drafts");
        await page.close();await browser.close();browser=undefined;
        browser=await chromium.launchPersistentContext(profile,{headless:true,executablePath});
        page=await browser.newPage();await page.goto(url);
        await page.getByRole("heading",{name:"Доступ подтверждён",exact:true}).waitFor();
        await page.getByRole("button",{name:"Проверить результат",exact:true}).waitFor();
        assert.deepEqual(await page.evaluate(()=>Object.fromEntries(Object.entries(localStorage))),stored);
        const retried=[];
        await page.route("**/v1/commands/space.create",route=>{retried.push(route.request().postData());return route.continue();});
        await page.getByRole("button",{name:"Проверить результат",exact:true}).click();
        await page.getByRole("heading",{name:"Незавершённые действия",exact:true}).waitFor({state:"hidden"});
        assert.equal(await page.getByRole("link",{name:lostName,exact:true}).count(),1);
        assert.deepEqual(retried,[bodies[0]],"Host restart changed the original intention bytes");
        assert.equal(await page.evaluate(()=>localStorage.length),0);
        await page.close();await browser.close();browser=undefined;
        assert.deepEqual((await command("space.read",{space})).names,["Process survives browser closure"]);
        assert.equal(control("status").url,url);
    }
    assert.equal(callCli("stop","--key-file",resolve(directory,"local-session.json")).exitCode,1,"Business access managed the process");
    assert.equal(control("status").stopping,false);
    await stop();
    url=await start();
    assert.deepEqual((await command("space.read",{space})).names,["Process survives browser closure"]);
    await stop();
    console.log(`Desktop lifecycle passed: ${paths.length} browsers closed; agent HTTP/owner CLI/denied business key/graceful stop/stable origin/persisted unknown intention/exact replay/no duplicates/restart/data preservation.`);
} finally {
    await browser?.close();
    if(host) {const stopped=callCli("stop");if(stopped.exitCode!==0)host.kill();await host.exited;}
    if(process.platform==="win32") {
        const clean=Bun.spawnSync([fixture,"--cleanup-devices",directory],{cwd:root,stdout:"pipe",stderr:"pipe"});
        assert.equal(clean.exitCode,0,"Device secret cleanup failed");
    }
    assert.equal(dirname(directory),resolve(tmpdir()));
    assert.ok(basename(directory).startsWith("zedone-lifecycle-"));
    await rm(directory,{recursive:true,force:true});
}
