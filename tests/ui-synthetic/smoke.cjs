const {chromium} = require('playwright-core');
const fs = require('node:fs/promises');
const path = require('node:path');
const assert = require('node:assert/strict');
const testOverlay = require('./overlay.cjs');
const root = path.resolve(__dirname, '../../ui');
const output = path.resolve(__dirname, '../../target/ui-synthetic/screenshots');
const csp = require('../../crates/kestrel-app/tauri.conf.json').app.security.csp;
const config = {
  allow_cloud:false, gemini_base_url:"https://generativelanguage.googleapis.com/v1beta", openai_compat_base_url:"http://127.0.0.1:11434/v1",
  allowed_hosts:[], planner_model:"ollama:qwen2.5vl:7b",planner_fallbacks:[],advanced_planner_model:"gemini:example",
  advanced_fallbacks:["gemini:example2","gemini:example3"],use_advanced_planner:false,grounder_model:"gemini-computer-use:example",grounder_fallbacks:[],
  decider_model:"local",decider_fallbacks:[],live_model:"gemini-live:example",live_fallbacks:[],stt_model:"gemini:example",stt_fallbacks:[],
  language:"en",stt_language:"en",max_edge:1024,jpeg_quality:72,max_turns:10,risk_threshold:.6,risk_fast_path:true,speak_replies:true,clear_clipboard_on_exit:false,
  avatar_follow_cursor:true,display_id:1,microphone_device:"",app_notes:{"app.exe":"<input id=bad>"}
};
const snap = {mode:'dry-run',busy:false,live_active:false,ptt_active:false,private_app:null,private_pid:null,monitor_available:true,overlay_origin:[-200,0],
  has_gemini_key:true,has_openai_key:false,logs:["test"],startup_error:null,config};
const crashes=[];
let browser;
async function page(name,width,height,scale=1, reducedMotion='no-preference') {
  const page=await browser.newPage({viewport:{width,height},deviceScaleFactor:scale, reducedMotion});
  page.setDefaultTimeout(8000);
  page.on('pageerror',err=>{console.error(err);crashes.push(err.message)});
  page.on('console',msg=>{if(msg.type()==='error') {crashes.push(msg.text()); console.error(msg.text());}});
  await page.route('**/*',async r=>{
    const url=new URL(r.request().url());
    const filename=url.pathname.slice(1);
    if(url.origin!=='https://synthetic.invalid' || !/^[-\w]+\.(?:html|css|js|svg)$/.test(filename)) return r.abort();
    await r.fulfill({path:path.join(root,filename),headers:{'Content-Security-Policy':csp}});
  });
  await page.exposeFunction('resizeHud',height=>page.setViewportSize({width,height}));
  await page.addInitScript((snap)=>{
    const listeners = new Map();
    window.fire=(evt,payload)=>listeners.get("kestrel:"+evt)({payload});
    window.calls=[];
    window.reloadSettings=config=>{snap.config=config;return window.fire('settings-changed');};
    window.audioMock={devices:['Test mic','Test mic 2 '],peak:.32};
    window.__TAURI__={
      event:{listen(name,fn){ listeners.set(name,fn); }},
      window:{getCurrentWindow(){return {hide(){return Promise.resolve()}}}},
      core:{async invoke(name,args) {
        window.calls.push({name,args});
        switch(name){
          case 'get_status':return structuredClone(snap);
          case 'list_displays':return [{id:1,width:1920,height:1080,primary:true},{id:2,width:2560,height:1440,primary:false}];
          case 'list_windows':return [{pid:1,start_time:"133123456789123457",exe_name:"app.exe",title:"Test",sensitive:false}];
          case 'set_private_target':snap.private_pid=args.pid;snap.private_app=args.pid?'app.exe':null;return snap.private_app;
          case 'test_connection':return ['qwen2.5vl:7b','other:1','<script>'];
          case 'test_vision':return 1382;
          case 'list_microphones':return [...window.audioMock.devices];
          case 'test_microphone':{
            const audio=window.audioMock;
            if(args.device && !audio.devices.includes(args.device)) throw 'Microphone disconnected';
            if(audio.pause) await new Promise(resolve=>{audio.resume=resolve;});
            return audio.peak;
          }
          case 'test_speaker':return null;
          case 'import_gemrouter':
            snap.config.allow_cloud=true;
            snap.config.allowed_hosts=['synthetic.invalid'];
            snap.config.planner_model='gemini:example';
            snap.config.gemini_base_url='https://synthetic.invalid/v1beta';
            snap.has_gemini_key=true;
            return snap.config;
          case 'save_settings':snap.config=args.payload.config;return;
          case 'resize_hud':return window.resizeHud(args.height);
          case 'set_mode':
            if(args.mode==='background' && !snap.private_pid)throw 'Missing target';
            if(window.pauseMode) await new Promise(resolve=>{window.resumeMode=resolve;});
            snap.mode=args.mode;
            window.fire('mode',snap.mode);
            return snap.mode;
          case 'submit_text':if(args.text==='fail')throw 'Error!';return;
          case 'start_ptt':await new Promise(r=>setTimeout(r,80));window.fire('busy',true);window.fire('ptt',true);return;
          case 'stop_ptt':window.fire('busy',false);window.fire('ptt',false);return;
          case 'toggle_live':snap.live_active=!snap.live_active;window.fire('live-state',snap.live_active);return snap.live_active;
          case 'respond_confirm':window.fire('confirm-closed',args.id);return;
          case 'clear_overlay':window.fire('overlay-mark',{kind:'clear'});return;
          case 'stop_all':window.fire('busy',false);return;
          default:throw 'unknown command '+name;
        }
      }}
    };
  },snap);
  await page.goto('https://synthetic.invalid/'+name+'.html');
  await page.waitForSelector('html[data-ready=true]');
  return page;
}
const picture=(p,name)=>p.screenshot({path:path.join(output,name+'.png'),omitBackground:true});
const fire=(p,evt,payload)=>p.evaluate(([evt,x])=>window.fire(evt,x),[evt,payload]);
async function noXOverflow(p) {
  const overflow=await p.evaluate(()=>Array.from(document.querySelectorAll('body, main, section, article, footer, header, form, .row, nav, fieldset')).filter(el=>el.clientWidth && el.scrollWidth>el.clientWidth+1).map(el=>el.id||el.nodeName));
  assert.deepEqual(overflow,[]);
}
async function testLanguages() {
  const p=await page('settings',760,560);
  assert.equal(await p.inputValue('#language'),'en');
  assert.equal(await p.textContent('#connectionTitle'),'Connection');
  await p.selectOption('#language','it');
  await p.click('#discard');
  await p.waitForFunction(()=>document.querySelector('#language').value==='en' && !document.querySelector('#language').disabled);
  const h=await page('hud',570,108);
  const o=await page('overlay',570,108);
  await h.fill('#cmdInput','Guide → Guida');
  for(const [lang,title,save,guide,phase,approve,risk,settings] of [
    ['it','Connessione','Salva','Guida','Pronto','Approva una volta','Rischio stimato','Impostazioni'],
    ['en','Connection','Save','Guide','Ready','Approve once','Estimated risk','Settings']
  ]) {
    await p.selectOption('#language',lang);
    assert.notEqual(await p.getAttribute('html','lang'),lang);
    await p.click('#saveBtn');
    await p.waitForFunction(lang=>document.documentElement.lang===lang && !document.querySelector('#language').disabled,lang);
    assert.equal(await p.textContent('#connectionTitle'),title);
    assert.equal((await p.textContent('#saveBtn')).trim(),save);
    assert.equal(await p.inputValue('#sttLang'),'en');
    const saved=await p.evaluate(()=>window.calls.filter(c=>c.name==='save_settings').at(-1).args.payload);
    assert.deepEqual(saved,{config:{...config,language:lang},gemini_api_key:null,openai_compat_api_key:null});
    for(const panel of ['connection','models','privacy','activity']) {
      await p.click('[data-panel='+panel+']');
      await noXOverflow(p);
    }
    await p.click('[data-panel=connection]');
    await h.evaluate(config=>window.reloadSettings(config),saved.config);
    await fire(o,'language',lang);
    assert.equal(await o.getAttribute('html','lang'),lang);
    assert.equal(await h.getAttribute('html','lang'),lang);
    assert.equal(await h.inputValue('#cmdInput'),'Guide → Guida');
    assert.equal((await h.textContent('[value=guide]')).trim(),guide);
    assert.equal(await h.textContent('#phase'),phase);
    assert.equal(await h.getAttribute('#settingsBtn','aria-label'),settings);
    await fire(h,'confirm-request',{id:lang,command:'type "Guide → Guida"',reason:'app.exe',countdown_s:60,risk:.8});
    await h.waitForFunction(()=>innerHeight===300);
    assert.equal(await h.textContent('#confirmCmd'),'type "Guide → Guida"');
    assert.equal(await h.textContent('#approveBtn'),approve);
    assert.equal(await h.textContent('#confirmReason'),'app.exe · '+risk+' 80%');
    await noXOverflow(h);
    await h.click('#denyBtn');
    await h.waitForFunction(()=>innerHeight===108);
  }
  await h.evaluate(()=>window.reloadSettings({}));
  assert.equal(await h.getAttribute('html','lang'),'en');
  await Promise.all([p.close(),h.close(),o.close()]);
  console.log('English and Italian settings, HUD, confirmations and overlay tested');
}
async function testAudioSettings() {
  const p=await page('settings',760,560);
  const calls=name=>p.evaluate(name=>window.calls.filter(c=>c.name===name).map(c=>c.args),name);
  const tone=value=>p.waitForSelector('#audioStatus[data-tone='+value+']');
  await p.click('[data-panel=models]');
  assert.equal(await p.inputValue('#microphoneDevice'),'');
  const device='Test mic 2 '; // Windows may include trailing whitespace in device names.
  await p.selectOption('#microphoneDevice',device);
  assert(await p.isEnabled('#saveBtn'));
  await p.evaluate(()=>{window.audioMock.pause=true;});
  await p.click('#testMicrophone');
  await p.waitForFunction(()=>!!window.audioMock.resume);
  for(const id of ['testMicrophone','testSpeaker','microphoneDevice','saveBtn']) assert(await p.isDisabled('#'+id));
  assert.deepEqual(await calls('test_microphone'),[{device}]);
  assert.deepEqual(await calls('save_settings'),[]);
  await p.evaluate(()=>{window.audioMock.pause=false;window.audioMock.resume();});
  await tone('success');
  assert.equal(await p.locator('#micPeak').getAttribute('aria-valuetext'),'-10 dBFS');
  assert.match(await p.textContent('#audioStatus'),/32\s*%/);
  await noXOverflow(p);
  await picture(p,'settings-microphone');

  await p.click('#saveBtn');
  await p.waitForFunction(()=>document.querySelector('#saveBtn').disabled && !document.querySelector('#controls').disabled);
  assert.equal((await calls('save_settings'))[0].payload.config.microphone_device,device);
  await p.evaluate(()=>{window.audioMock.devices=[];});
  await p.click('#refreshMicrophones');
  await p.waitForFunction(()=>document.querySelector('#microphoneDevice').selectedOptions[0].textContent.includes('Unavailable'));
  assert.equal(await p.inputValue('#microphoneDevice'),device);
  await p.click('#testMicrophone');
  await tone('error');
  assert.match(await p.textContent('#audioStatus'),/disconnected/);
  assert(await p.isHidden('#micPeak'));

  await p.evaluate(()=>{window.audioMock.peak=0;});
  await p.selectOption('#microphoneDevice','');
  await p.click('#testMicrophone');
  await tone('warning');
  assert.match(await p.textContent('#audioStatus'),/No signal/);
  assert.deepEqual(await calls('test_microphone'),[{device},{device},{device:''}]);
  await noXOverflow(p);
  await picture(p,'settings-silence');
  await fire(p,'busy',true);
  for(const id of ['testMicrophone','testSpeaker','saveBtn']) assert(await p.isDisabled('#'+id));
  await fire(p,'busy',false);
  await p.click('#testSpeaker');
  await tone('success');
  assert.equal((await calls('test_speaker')).length,1);
  assert(await p.isHidden('#micPeak'));
  await p.click('#saveBtn');
  assert.deepEqual((await calls('save_settings')).map(c=>c.payload.config.microphone_device),[device,'']);
  assert.deepEqual(await calls('test_connection'),[]);
  assert.deepEqual(await calls('test_vision'),[]);
  await p.close();
  console.log('Audio settings tested with simulated devices');
}
async function run(){
  await fs.mkdir(output,{recursive:true});
  browser=await chromium.launch({channel:process.env.KESTREL_TEST_BROWSER || 'chrome',headless:true});
  if(process.argv.includes('--hud')) return testHud();
  await testOverlay(page,picture);
  assert.deepEqual(crashes,[]);
  if(process.argv.includes('--overlay')) return;
  await testLanguages();
  const p=await page('settings',940,720);
  await picture(p,'settings');
  await noXOverflow(p);
  assert.equal(await p.locator('#bad').count(),0);
  await p.click('#testBtn');
  await p.selectOption('#modelList','other:1');
  await p.click('#useModel');
  assert.equal(await p.inputValue('#plannerModel'),'other:1');
  assert(await p.isDisabled('#testBtn'));
  await p.click('#discard');
  await p.fill('#geminiKey','new');
  await fire(p,'settings-hidden');
  assert.equal(await p.inputValue('#geminiKey'),'');
  await fire(p,'settings-opened');
  await p.check('#forgetGemini');
  await p.click('#saveBtn');
  const saved=await p.evaluate(()=>window.calls.find(c=>c.name==='save_settings').args.payload);
  assert.deepEqual(saved,{config,gemini_api_key:"",openai_compat_api_key:null});
  await p.click('#importGrBtn');
  await p.click('#cancelImport');
  assert.equal(await p.evaluate(()=>window.calls.some(c=>c.name==='import_gemrouter')), false);
  await p.click('#importGrBtn');
  await p.click('#confirmImport');
  await p.waitForFunction(()=>document.querySelector('#allowCloud').checked);
  assert.equal(await p.inputValue('#plannerModel'),'example');
  await p.click('#testVision');
  await p.waitForFunction(()=>document.querySelector('#testResult').textContent.includes('1382 ms'));
  await picture(p,'probe');
  await p.setViewportSize({width:760,height:560});
  for(const name of ['connection','models','activity','privacy']){
    await p.click('[data-panel='+name+']');
    await noXOverflow(p);
    await picture(p,name+'-min');
  }
  await p.selectOption('#windowSelect','0');
  await p.click('#setTargetBtn');
  const target=await p.evaluate(()=>window.calls.find(c=>c.name==='set_private_target').args);
  assert.deepEqual(target,{pid:1,startTime:"133123456789123457"});
  await p.click('#clearTargetBtn');
  await p.fill('#noteApp','abc.exe');
  await p.fill('#noteText','<svg id=malicious>');
  await p.click('#addNoteBtn');
  assert.equal(await p.locator('#malicious').count(),0);
  await p.fill('#maxEdge','5');
  await p.click('[data-panel=models]');
  await p.click('#saveBtn');
  assert(await p.isVisible('#privacy'));
  console.log('Settings tested');
  await testAudioSettings();
  await testHud();
}
async function testHud(){
  const active='#modeSelect button[aria-pressed=true]';
  const mode=name=>'#modeSelect button[value="'+name+'"]';
  const selected=h=>h.locator(active).getAttribute('value');
  for(const [width,scale] of [[660,1.25],[660,2],[570,1],[500,1.5]]) {
    const p=await page('hud',width,108,scale);
    await fire(p,'overlay-mark',{kind:'point'});
    await fire(p,'busy',true);
    await fire(p,'avatar-state','thinking');
    await fire(p,'private-app','Synthetic-application-name.exe');
    await noXOverflow(p);
    const layout=await p.evaluate(()=>{
      const buttons=[...document.querySelectorAll('#modeSelect button')];
      return buttons.map(b=>{
        const r=b.getBoundingClientRect();
        return r.left>=0 && r.right<=innerWidth && r.top>=0 && r.bottom<=innerHeight &&
          b.clientWidth>=b.scrollWidth && b.clientHeight>=b.scrollHeight &&
          b.contains(document.elementFromPoint(r.left+r.width/2,r.top+r.height/2));
      });
    });
    assert.deepEqual(layout,[true,true,true,true]);
    assert.equal(await p.locator('#modeSelect button:disabled').count(),4);
    if(scale===2) await picture(p,'hud-busy');
    await p.close();
  }
  const h=await page('hud',660,108);
  await picture(h,'hud');
  await noXOverflow(h);
  await h.click('#pttBtn');
  await h.waitForFunction(()=>window.calls.some(c=>c.name==='stop_ptt'));
  await h.click('#liveBtn');
  assert.equal(await h.locator('#modeSelect button:disabled').count(),4);
  await h.click('#liveBtn');
  await h.fill('#cmdInput','fail'); await h.press('#cmdInput','Enter');
  await h.waitForSelector('#message');
  await picture(h,'error');
  assert.equal(await h.inputValue('#cmdInput'),'fail');
  await h.fill('#cmdInput','ok'); await h.click('#sendBtn');
  await h.waitForFunction(()=>!document.querySelector('#cmdInput').value);
  await h.focus(mode('dry-run'));
  await h.keyboard.press('End');
  assert(await h.locator(mode('drive')).evaluate(b=>b===document.activeElement));
  assert.equal(await selected(h),'dry-run');
  await h.keyboard.press('Home');
  await h.keyboard.press('ArrowRight');
  await h.keyboard.press('Space');
  assert.equal(await selected(h),'guide');
  await h.click(mode('background'));
  await h.waitForFunction(()=>document.querySelector('#toast').textContent==='Missing target');
  assert.equal(await selected(h),'guide');
  assert.equal(await h.locator(active).count(),1);
  await h.evaluate(async()=>{
    await window.__TAURI__.core.invoke('set_private_target',{pid:1});
    window.fire('private-app','app.exe');
    window.pauseMode=true;
  });
  await h.click(mode('background'));
  assert.equal(await selected(h),'guide');
  assert(await h.isDisabled(mode('drive')));
  await h.dispatchEvent(mode('drive'),'click'); // e.g. a second queued activation
  assert.equal(await h.evaluate(()=>window.calls.filter(c=>c.name==='set_mode').length),3);
  await h.evaluate(()=>{window.pauseMode=false;window.resumeMode();});
  await h.waitForSelector(mode('background')+'[aria-pressed=true]');
  await h.focus(mode('background'));
  await h.keyboard.press('ArrowRight');
  await h.keyboard.press('Enter');
  assert.equal(await selected(h),'drive');
  assert.match(await h.textContent('#toast'),/sensitive or uncertain actions/);
  await h.click('#dismiss');
  await h.waitForFunction(()=>innerHeight===108);
  await picture(h,'hud-drive');
  await fire(h,'busy',true);
  await fire(h,'overlay-mark',{kind:'point'});
  const request = {id:'123',command:'type "<svg id=bad>\u202e hello" '.repeat(8),reason:'Sensitive action',countdown_s:60,risk:.8};
  await fire(h,'confirm-request',request);
  await h.waitForFunction(()=>innerHeight===300);
  assert.match(await h.textContent('#confirmTarget'),/Drive Auto · app.exe/);
  await picture(h,'confirm');
  await noXOverflow(h);
  await fire(h,'confirm-closed','not-current');
  assert(await h.isVisible('#confirmCard'));
  assert.equal(await h.locator('#bad').count(),0);
  await h.keyboard.press('Escape');
  await h.waitForFunction(()=>innerHeight===108);
  assert(!await h.isVisible('#confirmCard'));
  await fire(h,'confirm-request',{...request,id:'456',command:'click 100 200'});
  await h.waitForFunction(()=>innerHeight===300);
  await picture(h,'short-confirm');
  await h.click('#approveBtn');
  await h.waitForFunction(()=>innerHeight===108);
  assert.deepEqual(await h.evaluate(()=>window.calls.filter(c=>c.name==='respond_confirm').map(c=>c.args)),[{id:'123',approved:false},{id:'456',approved:true}]);
  await fire(h,'busy',false);
  await h.click('#clearBtn');
  await fire(h,'error','oops!'.repeat(250));
  await h.waitForFunction(()=>innerHeight>240);
  await picture(h,'long-error');
  await noXOverflow(h);
  console.log('HUD tested');
  assert.deepEqual(crashes,[]);
}
run().catch(e=>{console.error(e);process.exitCode=1;}).finally(()=>browser?.close());
