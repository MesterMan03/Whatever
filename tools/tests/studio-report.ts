// Static, offline viewer for the actual editor frames. The test only calls this
// once its asset, input, server and installation integrity assertions pass.
import { readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const steps = [
  [
    "01-home",
    "Get started",
    "Choose Create a mod. The first screen explains where to find the game and why your workspace lives separately.",
  ],
  [
    "01a-missing-game",
    "Recover from a missing game",
    "Try to create a game-specific mod without a target. Studio explains which folder or project to select and keeps your entries.",
  ],
  [
    "02-create",
    "Target the packed game",
    "Enter Pulse Lab and check the suggested ID. Choose the installed Coinwatch folder and a different parent for the workspace.",
  ],
  [
    "03-workspace",
    "Follow the Guide",
    "The new workspace opens on built-in instructions. Game Assets is already visible on the right.",
  ],
  [
    "03a-compact",
    "Check the compact layout",
    "The same guide at 1080 × 720. Panels can be collapsed to free up space.",
  ],
  [
    "03b-tutorial",
    "Open the Coinwatch tutorial",
    "The built-in Guide lists the exact assets, edit methods and values. The first four edits require no code.",
  ],
  [
    "09-modify",
    "Choose a patch type",
    "Preview sentinel.wprefab and choose Modify. The menu describes the available methods for this file.",
  ],
  [
    "11-fields",
    "Edit the sentinel",
    "Filter fields by scale and leave All axes on. Change the single value to 1.25.",
  ],
  [
    "12-review",
    "Read the diff",
    "Review the three changed coordinates in context, then save the text patch.",
  ],
  [
    "14a-picker",
    "Choose a mounted texture",
    "Open pulse.wprefab as a structural patch. Browse the installed assets for pink.png and use its path.",
  ],
  [
    "15-structure",
    "Review the changed property",
    "Only the Pulse texture field changes. The structural patch can still apply after unrelated formatting changes.",
  ],
  [
    "16a-two-coins",
    "Distinguish two coin files",
    "The world texture and the HUD sprite share a filename. Their folder paths distinguish them.",
  ],
  [
    "18-mint",
    "Source the new color",
    "Choose Binary patch and then Use game file. Select mint.png from the starter library.",
  ],
  [
    "19-coin",
    "Compare the world coin",
    "The binary edit changes the original gold texture to mint. Both textures are shown at an enlarged scale.",
  ],
  [
    "20-context-menu",
    "Replace an entire asset",
    "Right-click the starter library’s orange.png and choose Replace asset.",
  ],
  [
    "21-purple",
    "Choose the replacement",
    "Use the purple texture as the full replacement. Save the copy in the mod workspace.",
  ],
  [
    "23-source",
    "Read the original script",
    "Inspect ProjectileWeapon.ts through a read-only game tab. Review Projectile.ts and the controls before writing the mixin.",
  ],
  [
    "27-selectors",
    "Check the bundled API",
    "Consult the Guide for method selectors and wrappers. The reference is included in Studio and works offline.",
  ],
  [
    "28a-example",
    "Copy the complete mixin",
    "Find Pulse Lab mixin in the Guide. Use Copy code to keep the worked example on the clipboard while creating the hook.",
  ],
  [
    "29-find",
    "Find the function",
    "Look for the original fireProjectile function with Find. The game script stays read-only.",
  ],
  [
    "29a-hook",
    "Pick a real hook",
    "Choose fireProjectile(options) from the compiler’s list and choose Wrap call. Studio shows the selector before creating the file.",
  ],
  [
    "30-stub",
    "Start with a typed wrapper",
    "Studio generates a pass-through wrapper with argument and result types from the game script.",
  ],
  [
    "31a-mixin",
    "Enter the custom logic",
    "Paste TypeScript into the editable mixin tab and press Ctrl+S. The new code switches modes, changes the HUD and wraps the firing function.",
  ],
  [
    "31b-tabs",
    "Revisit a working copy",
    "Use Tabs to move between the sentinel diff and the mixin after opening several read-only scripts.",
  ],
  [
    "31c-remove",
    "Remove a change",
    "Remove a working copy through Changes. The editor asks before archiving the edit and its baseline.",
  ],
  [
    "31d-restored",
    "Undo the removal",
    "Restore the archived edit. Five working copies are ready again.",
  ],
  [
    "32-checked",
    "Validate both sides",
    "Check changes saves edits and validates both client and server content.",
  ],
  [
    "33-review",
    "Review the package",
    "Check all five edits and the destination before building the .wmod.",
  ],
  [
    "34-package",
    "Build Pulse Lab",
    "Studio shows the output size and where to install the file. The editor workspace remains editable.",
  ],
  [
    "35-log",
    "Check the build log",
    "Build log opens the Console next to Files with the final package path.",
  ],
  [
    "35a-start",
    "Test in Studio",
    "Start a server in Wasm. Studio saves the workspace and runs the normal player without a window or sound.",
  ],
  [
    "35b-server",
    "Try the command",
    "After Coinwatch loads, send prism in the Console. The running game replies with Prism hitscan.",
  ],
  [
    "35c-stopped",
    "Switch back and stop",
    "Press Up and Enter to send prism again and check for Pulse projectile. Stop server closes the test session.",
  ],
  [
    "35d-recent",
    "Come back to the workspace",
    "Use File → Welcome / Close Project and choose pulse_lab under Recent projects.",
  ],
  [
    "35e-reopen",
    "Verify the saved changes",
    "All five working copies are still available. Open sentinel.wprefab and check the same three scale edits.",
  ],
  [
    "36-sdks",
    "Read the SDK guide",
    "Start a second workspace named Beacon to publish a TypeScript file.",
  ],
  [
    "36a-handler",
    "Find a message handler",
    "Use the Publish Beacon example in the Guide. Copy its handler for the provider’s startup script.",
  ],
  [
    "38-template",
    "Create Beacon’s SDK",
    "Select Scripts & SDK, create the template and save Mod settings.",
  ],
  [
    "39-sdk",
    "Review the public entry point",
    "The public file exports a Status type and a status() function. It runs in the caller’s VM.",
  ],
  [
    "39a-handler",
    "Implement the provider",
    "In Beacon’s startup script, register a message handler. Build the package and install it only in a private game copy.",
  ],
  [
    "40a-universal",
    "Keep compatibility universal",
    "Receiver can use a test game to discover SDK providers without recording that game in its compatibility manifest.",
  ],
  [
    "40b-consumer",
    "Find a consumer example",
    "Copy the status request from Call Beacon from Receiver. The import needs a direct dependency.",
  ],
  [
    "41-dependency",
    "Declare a direct dependency",
    "In a third workspace named Receiver, enable Beacon under Dependencies and use the displayed import.",
  ],
  [
    "42-import",
    "Call the typed API",
    "Use api.Status and await api.status() from Receiver. The language service and the actual running player verify this call.",
  ],
  [
    "43-receiver",
    "Build Receiver",
    "The two new packages are tested together with Pulse Lab in a clean copy of Coinwatch.",
  ],
  [
    "44-reply",
    "See Beacon respond",
    "Run Receiver with the installed Beacon package. BEACON_READY true in Studio’s Console is the actual reply from the provider.",
  ],
] as const;

function escape(text: string) {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

export function writeReport(
  out: string,
  report: { sha256: string; vms: string[]; sdk: { signature: string }; installed: string[] },
  unchanged: number,
) {
  for (const [id] of steps) statSync(join(out, id + ".png"));
  const bytes = statSync(join(out, "pulse_lab.wmod")).size;
  const lines = readFileSync(join(out, "client-input.txt"), "utf8");
  const inventory = readFileSync(join(out, "assets.txt"), "utf8");
  const frames = steps
    .map(
      ([file, title, description], i) => `
    <article id="${file}" ${i === 0 ? "" : "hidden"}>
      <a class="frame" href="${file}.png" target="_blank" rel="noopener" title="Open the original screenshot">
        <img ${i === 0 ? "src" : "data-src"}="${file}.png" alt="${escape(title)} in Whatever Studio">
      </a>
      <footer><span>${String(i + 1).padStart(2, "0")} / ${steps.length}</span><div><h2>${escape(title)}</h2><p>${escape(description)}</p></div></footer>
    </article>`,
    )
    .join("");
  const items = steps
    .map(
      ([file, title], i) =>
        `<a href="#${file}"><span>${String(i + 1).padStart(2, "0")}</span> ${escape(title)}</a>`,
    )
    .join("");
  const html = `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Pulse Lab · Whatever Studio walkthrough</title>
<style>
:root{color-scheme:dark;--base:#14171c;--surface:#1c2026;--line:#333a46;--light:#eff4fc;--muted:#a9b8cb;--blue:#8ebeff;--pass:#72dfb1}
*{box-sizing:border-box}body{margin:0 auto;padding:0 4vw 4rem;max-width:1760px;background:var(--base);color:var(--light);font:15px/1.5 "Segoe UI",system-ui,sans-serif}
a{color:var(--blue);text-decoration:none}a:hover{text-decoration:underline}a:focus-visible,button:focus-visible{outline:2px solid var(--blue);outline-offset:3px}
header,.toolbar,header div,footer,.controls,.downloads{display:flex;align-items:center;gap:14px}
header{height:74px;border-bottom:1px solid var(--line);justify-content:space-between;font-weight:600}header svg{width:37px;fill:var(--blue)}header a{font-weight:400}
h1,h2,h3,p{margin:0}h1{font-size:clamp(28px,3vw,48px);letter-spacing:-.03em;line-height:1.13;font-weight:650}h2{font-size:21px;font-weight:600}h3{font-size:16px;margin-bottom:8px}p{color:var(--muted);max-width:78ch;margin-top:5px}
.toolbar{justify-content:space-between;align-items:flex-end;margin:30px 0 24px}.controls{gap:7px}.controls a,button,.downloads a{font:inherit;font-weight:550;border:1px solid #3c4656;padding:8px 15px;border-radius:6px;color:var(--light);background:#262d37;cursor:pointer;white-space:nowrap}button:hover,.downloads a:hover{background:#333e51;text-decoration:none}button:disabled{opacity:.42;cursor:default}
.controls a.primary,.downloads a.primary{background:var(--blue);border-color:transparent;color:#0f2030;text-decoration:none}.layout{display:grid;grid-template-columns: minmax(0,1fr) clamp(230px,21vw,322px);gap:22px}
.frame{display:flex;align-items:center;justify-content:center;aspect-ratio:1.6;background:#0e1013;border-radius:8px;border:1px solid var(--line);overflow:hidden}
.frame img{width:100%;height:100%;object-fit:contain;display:block;min-width:0}footer{align-items:flex-start;padding:21px 0;min-height:110px}footer span,nav span{font:13px/1.6 ui-monospace,Consolas,monospace;color:var(--muted);white-space:nowrap}footer span{padding-top:5px}
aside{position:relative}nav{position:absolute;inset:0;overflow:auto;scrollbar-color:#586478 transparent;scrollbar-width:thin;padding:4px 7px 4px 3px}nav a{display:flex;align-items:baseline;gap:12px;padding:10px 12px;border-radius:6px;color:#c3cede;font-size:14px}
nav a:hover{background:#222831;text-decoration:none}nav a[aria-current]{background:#293a53;color:white}nav a[aria-current] span{color:var(--blue)}
section{padding:26px 0;border-top:1px solid var(--line);margin-top:22px}.tests{display:grid;grid-template-columns:repeat(auto-fit,minmax(240px,1fr));gap:18px;margin:20px 0}
.tests div{padding:18px;background:var(--surface);border:1px solid var(--line);border-radius:8px}.tests h3{color:var(--pass)}code{color:#d7e8ff;font-size:.95em;overflow-wrap:anywhere}pre{background:#101318;padding:14px 18px;font:13px/1.7 ui-monospace,Consolas,monospace;white-space:pre-wrap;overflow-wrap:anywhere;border-radius:6px}details{border-top:1px solid var(--line);padding:13px 0}summary{cursor:pointer;color:var(--blue)}.downloads{flex-wrap:wrap;margin:20px 0}.links{display:flex;flex-wrap:wrap;gap:12px 22px;margin-top:18px}.note{font-size:14px;max-width:100ch}
@media(max-width:980px){.layout{grid-template-columns:1fr;gap:4px}aside{height:148px}nav{border:1px solid var(--line);border-radius:6px}.toolbar{align-items:flex-start;flex-direction:column}.controls{flex-wrap:wrap}footer{min-height:0}header{font-size:14px}body{font-size:14px}}
</style></head>
<body><header><div><svg viewBox="0 0 31 26" aria-hidden="true"><path d="M2 4H7L6 15 13 4H19L18 15 25 4H31L19 23H12L13 13 7 23H1Z"/></svg>Whatever Studio</div><a href="#evidence">Test results ↓</a></header>
<main><div class="toolbar"><div><h1>Pulse Lab for Coinwatch</h1><p>From a packed game to a working mod in ${steps.length} editor captures.</p></div><div class="controls">
<button id="prev" aria-label="Previous screenshot">← Back</button><button id="next" aria-label="Next screenshot">Next →</button><a class="primary" href="pulse_lab.wmod" download>Get .wmod</a></div></div>
<div class="layout"><div aria-live="polite">${frames}</div><aside><nav aria-label="Walkthrough">${items}</nav></aside></div>
<p class="note">Use the arrow keys to step through the run. Select an image for full size. These captures come from real Studio UI frames rendered on the CPU. The replay used simulated clicks, scrolling and text input. It never opened a desktop window.</p>
<section id="evidence"><h2>Verified in the engine</h2><p>${bytes.toLocaleString("en-US")} bytes in Pulse Lab · ${unchanged} installed game files unchanged · ${report.vms.map((vm) => (vm === "wasm" ? "QuickJS (Wasm)" : "JavaScriptCore")).join(" and ")}</p>
<div class="tests">
<div><h3>Five edits applied</h3><p>Verified the scale, the two texture edits, the replacement and the mixin in both client and server asset views. The HUD coin stayed unchanged.</p></div>
<div><h3>Both modes worked</h3><p>The client HUD switched with Q and the west controller button. Server play registered one instant kill with no projectile, then one projectile after switching back.</p></div>
<div><h3>Three mods ran together</h3><p>Receiver got a typed reply from Beacon. The TypeScript language service returned <code>${escape(report.sdk.signature)}</code>. The source file matched byte for byte.</p></div>
</div>
<details open><summary>Client input and HUD</summary><pre>${escape(lines.trim())}</pre></details>
<details><summary>Installed package in the player</summary><pre>${escape(report.installed.join("\n"))}</pre></details>
<details><summary>All resolved assets</summary><pre>${escape(inventory.trim())}</pre></details>
<div class="links"><a href="actions.txt">Interaction trace</a><a href="installation.json">File hashes</a><a href="package.txt">Package entries</a>
<a href="runtime.json">Runtime results</a><a href="workspace-player.log">Workspace log</a><a href="package-player.log">Installed log</a>
<a href="sdk-player.log">Combined log</a>${report.vms.length > 1 ? '<a href="jsc-player.log">JavaScriptCore log</a>' : ""}</div>
</section>
<section><h2>Try it locally</h2><p>Put pulse_lab.wmod in the mods_user folder beside Coinwatch’s mods folder, then restart Coinwatch. Press Q or the west controller button to switch. Remove the package to uninstall. The Beacon and Receiver SDK example is optional. Install those two together.</p>
<div class="downloads"><a class="primary" href="pulse_lab.wmod" download>Pulse Lab</a><a href="pulse_lab/changes/mixin/core/scripts/ProjectileWeapon.ts" download>Mixin source</a><a href="beacon.wmod" download>Beacon</a><a href="receiver.wmod" download>Receiver</a><a href="beacon/scripts/sdk.ts" download>SDK source</a></div>
<p class="note">Pulse Lab SHA-256 &nbsp;<code>${report.sha256}</code></p>
<p class="note">The client test used synthetic device states and silent audio. It checked the HUD text and live entities without drawing 3D frames. The headless player used its normal command interface. Native OS dialogs, physical devices, display output and audio still need a desktop playtest.</p>
</section></main>
<script>
const frames=[...document.querySelectorAll("article")],nav=document.querySelector("nav"),items=[...nav.querySelectorAll("a")];
const prev=document.querySelector("#prev"),next=document.querySelector("#next");let active=-1;
function show(i){
 if(i<0||i>=frames.length)return;
 if(active>=0){frames[active].hidden=true;items[active].removeAttribute("aria-current")}
 active=i;const frame=frames[i],img=frame.querySelector("img");
 if(img.dataset.src&&!img.hasAttribute("src"))img.src=img.dataset.src;
 frame.hidden=false;items[i].setAttribute("aria-current","step");
 prev.disabled=i===0;next.disabled=i===frames.length-1;
 const item=items[i],top=item.offsetTop-nav.scrollTop;
 if(top<0||top+item.offsetHeight>nav.clientHeight)nav.scrollTop=item.offsetTop-0.4*nav.clientHeight;
}
function go(i){show(i);if(active>=0){try{history.replaceState(null,"","#"+frames[active].id)}catch{ /* Local file URLs can disallow pushState. */ }}}
items.forEach((item,i)=>item.addEventListener("click",event=>{event.preventDefault();go(i)}));
prev.onclick=()=>go(active-1);next.onclick=()=>go(active+1);
document.addEventListener("keydown",event=>{if(event.altKey||event.metaKey||event.ctrlKey)return;
 if(event.key==="ArrowLeft")go(active-1);if(event.key==="ArrowRight")go(active+1)});
show(Math.max(0,frames.findIndex(el=>el.id===location.hash.slice(1))));
</script></body></html>`;
  writeFileSync(join(out, "index.html"), html);
}
