import React,{useState as state,useEffect} from 'react'
import {motion} from 'motion/react'
import {House,Server,Workflow,CreditCard,Settings,Star,Signal,Trash2,SlidersHorizontal,ArrowLeft,Download,Layers,PanelTop,CheckCircle,Plus,Zap} from 'lucide-react'
import '@fontsource/geist-sans/latin-400.css'
import '@fontsource/geist-sans/latin-600.css'
import './style.css'
const pages=['Overview','Servers','Site rules','Subscriptions','Settings','Components','Popup']
const icons=[House,Server,Workflow,CreditCard,Settings,Layers,PanelTop]
const cities=['🇳🇱 Amsterdam AMS 24','🇩🇪 Frankfurt FRA 31','🇫🇷 Paris CDG 39','🇬🇧 London LHR 45','🇸🇪 Stockholm ARN 58','🇯🇵 Tokyo HND 118']
const modes=['Disconnected','Connecting','Connected','Switching','Reconnecting','Error']
const lines=Array.from({length:84},(_,j)=>Array.from({length:301},(_,i)=>{
 const x=i/300,t=j/84,a=x+t*.14
 const y=178+t*105-(113*Math.exp(-65*(a-.44)**2)+78*Math.exp(-65*(a-.81)**2))*(1-t*.65)+17*Math.sin(a*24+t*9)+7*Math.cos(x*54+t*7)+4*Math.sin(a*143)+2*Math.cos(a*352)
 return i*3+','+y.toFixed(1)
}).join(' '))
export function Terrain({mode=2,index=0}){
 const end=770-index%4*58
 return <svg className="terrain" viewBox="0 0 900 320" preserveAspectRatio="none" aria-hidden="true">
 {lines.map((l,i)=><polyline key={i} points={l} fill="none" stroke="#cbcdd0" opacity={.45-i*.004} strokeWidth=".65"/>)}
 {mode>0&&mode!==5&&<g key={index+':'+mode} className={mode===4?'retry':''}><path className="route" pathLength="1" d={'M70 248 C240 245 260 121 420 166 S590 98 '+end+' 87'} stroke="var(--lime)" strokeWidth="3" vectorEffect="non-scaling-stroke" fill="none"/><circle cx="70" cy="248" r="7" fill="white"/><circle className="pulse" cx={end} cy="87" r="12" fill="var(--lime)"/></g>}</svg>
}
export function Switch({on,toggle,label}:{on:boolean,toggle:()=>void,label:string}){
 return <button role="switch" aria-label={label} aria-checked={on} onClick={toggle}><i/></button>
}
function saved<T,>(key:string,initial:T){
 const [v,set]=state<T>(()=>JSON.parse(localStorage.getItem(key)??'null')??initial)
 useEffect(()=>{const sync=(e:StorageEvent)=>{if(e.key===key)set(JSON.parse(e.newValue!))};window.addEventListener('storage',sync);return()=>window.removeEventListener('storage',sync)},[])
 return [v,(x:T)=>{localStorage.setItem(key,JSON.stringify(x));set(x)}] as const
}
export default function App({start=0,compact=location.pathname.endsWith('popup.html')}){
 const [page,go]=state(start),[modal,open]=state(''),[msg,tell]=state('')
 const [servers,save]=saved('servers',cities),[idx,pick]=saved('index',0),[fav,star]=saved('fav',[0,1,2])
 const [rules,update]=saved<Record<string,string>>('rules',{'github.com':'Via VPN','youtube.com':'Direct','figma.com':'Via VPN','wikipedia.org':'Direct'})
 const [def,change]=saved('default','Via VPN'),[subs,store]=saved('subs',['PerRoute Premium','CloudLink'])
 const [prefs,set]=saved<Record<string,boolean>>('prefs',{'Show timer':true,'Auto-reconnect':true})
 const [active,connect]=saved('connected',true),[since,time]=saved('since',Date.now()-1421000)
 const [temp,status]=state<number|null>(null),[now,tick]=state(Date.now())
 const mode=temp??(active?2:0),small=compact||page===6
 useEffect(()=>{let id=setInterval(()=>tick(Date.now()),1000);return()=>clearInterval(id)},[])
 useEffect(()=>{if(temp===null||temp===5)return;let id=setTimeout(()=>{status(null);connect(true);time(Date.now());tick(Date.now())},1250);return()=>clearTimeout(id)},[temp,idx])
 useEffect(()=>{let id=setTimeout(()=>tell(''),2400);return()=>clearTimeout(id)},[msg])
 const [q,query]=state(''),[s,search]=state(''),[only,filter]=state(false)
 const nav=(p:number)=>{go(p);query('');search('');filter(false)}
 const server=servers[idx].split(' ')
 const route=(v:string,fn:(v:string)=>void,label:string)=><select aria-label={label} value={v} onChange={e=>fn(e.target.value)}><option>Via VPN</option><option>Direct</option></select>
 const edit=(k:string,v:string)=>update({...rules,[k]:v})
 const list=servers.map((x,i)=>({x,i})).filter(({x,i})=>x.toLowerCase().includes(q.toLowerCase())&&(!(page===0||only)||fav.includes(i)))
 const serverList=<article><h2><Zap/>{page===0?'Favorite servers':'Servers'}</h2><input placeholder="Search servers" value={q} onChange={e=>query(e.target.value)}/>
 {page===1&&<div className="row"><button onClick={()=>filter(!only)}>{only?'Show all':'Favorites only'}</button><button onClick={()=>{pick(0);status(1);nav(0)}}>Fastest server</button></div>}
 {list.map(({x,i})=>{let [flag,name,code,ping]=x.split(' ');return <div className={'row item '+(i===idx?'chosen':'')} key={i}>
 <button title="Favorite" aria-pressed={fav.includes(i)} onClick={()=>star(fav.includes(i)?fav.filter(n=>n!==i):[...fav,i])}><Star fill={fav.includes(i)?'var(--lime)':'none'}/></button>
 <button className="grow" onClick={()=>{pick(i);status(active?3:1);nav(0)}}>{flag} {name}<span/><Signal/>{ping} ms {idx===i&&<CheckCircle/>}</button></div>})}
 {!list.length&&<p>No matching servers</p>}<button onClick={()=>page===0?nav(1):open('Import')}>{page===0?'All servers':'Import'}</button></article>
 const matches=Object.keys(rules).filter(k=>k.includes(s.toLowerCase()))
 const sites=<article><h2><Workflow/>Site rules</h2><div className="row">Default route {route(def,change,'Default route')}</div><input placeholder="Search sites" value={s} onChange={e=>search(e.target.value)}/>
 {matches.map(k=><div key={k} className="row item"><span>{k}</span>{route(rules[k],v=>edit(k,v),k)}<button title={'Remove '+k} onClick={()=>{let next={...rules};delete next[k];update(next)}}><Trash2/></button></div>)}
 {!matches.length&&<p>No matching rules</p>}<button className="primary" onClick={()=>open('Add rule')}><Plus/>Add rule</button></article>
 const hero=<article className="hero"><Terrain mode={mode} index={idx}/><div className="row"><strong>{modes[mode]}</strong><Switch label="Connection" on={mode>0&&mode!==5} toggle={()=>{if(mode===0||mode===5)status(1);else{status(null);connect(false)}}}/></div>
 {prefs['Show timer']&&<code>{mode===2?new Date(Math.max(0,now-since)).toISOString().slice(11,19):'00:00:00'}</code>}
 {mode===5?<button onClick={()=>status(4)}>Retry connection</button>:mode>0&&<em style={{left:(770-idx%4*58)/9+'%'}}>{server[2]}</em>}
 <button className="location" onClick={()=>nav(1)}>{server[0]} {server[1]} <Signal/> {server[3]} ms ⌄</button></article>
 const logo=<b><svg width="30" height="30" viewBox="0 0 30 30"><path fill="var(--lime)" d="M2 9L10 2H26L29 8L18 19H11L20 9H2M2 11H10V21L2 29Z"/></svg>PerRoute</b>
 return <main className={(small?'small ':'')+(prefs['Reduce motion']?'still':'')}>
 {!small&&<aside>{logo}{pages.map((p,i)=>{const Icon=icons[i];return <button key={p} className={page===i?'selected':''} onClick={()=>nav(i)}><Icon/>{p}</button>})}</aside>}
 <section><header>{small?(page===0||page===6?logo:<button onClick={()=>nav(0)}><ArrowLeft/>Home</button>):<h1>{pages[page]}</h1>}<small>DEMO</small>
 {small?<button title="Settings" onClick={()=>nav(4)}><SlidersHorizontal/></button>:<button onClick={()=>open('Import')}><Download/> Import</button>}</header>
 <motion.div key={page} initial={{opacity:.4}} animate={{opacity:1}} transition={{duration:prefs['Reduce motion']?0:.22}}>
 {page===0||page===6?<>{hero}{small?<><article><small>CURRENT SITE</small><div className="row">github.com{route(rules['github.com']??def,v=>edit('github.com',v),'Current site')}</div></article><footer><button onClick={()=>nav(2)}>Site rules</button><button onClick={()=>nav(1)}>All servers</button></footer></>:<div className="grid">{serverList}{sites}</div>}</>:page===1?serverList:page===2?sites:page===3?<>{subs.map((n,i)=><article key={i}><h2>{n}</h2><p>{i===0?'286 / 1000 GB':i===1?'48 / 500 GB':'No usage yet'}</p><progress max="100" value={[28,10][i]||0}/><div className="row"><button onClick={()=>tell('Demo refreshed')}>Refresh</button><button onClick={()=>store(subs.filter((_,j)=>i!==j))}>Remove</button></div></article>)}{!subs.length&&<p>No subscriptions yet</p>}<button className="primary" onClick={()=>open('Add subscription')}>Add subscription</button></>:page===4?<article><h2>Preferences</h2>{['Show timer','Auto-reconnect','Reduce motion'].map(k=><div className="row item" key={k}>{k}<Switch label={k} on={!!prefs[k]} toggle={()=>set({...prefs,[k]:!prefs[k]})}/></div>)}<button onClick={()=>{nav(0);status(prefs['Auto-reconnect']?4:5)}}>Simulate interruption</button><button onClick={()=>open('Welcome')}>Onboarding</button><button onClick={()=>nav(3)}>Subscriptions</button>{!compact&&<button onClick={()=>nav(0)}>Overview</button>}{compact&&<a href="index.html" target="_blank">Open dashboard ↗</a>}</article>:<><article><h2>Obsidian Lime</h2><div className="row">{['#0A0B0C','#1A1B1E','#303136','#A1A1AA','#F5F6F3','#D8FF54','#FF625C','#FBBF24'].map(c=><button key={c} title={c} style={{background:c,flex:1}} onClick={()=>tell(c)}/>)}</div><h1>Geist Sans</h1><code>00:23:41 / AMS</code><p className="skeleton"/><button disabled>Disabled</button><button onClick={()=>open('Welcome')}>Welcome dialog</button></article>{modes.map((m,i)=><article key={m} className="hero"><Terrain mode={i}/><h2>{m}</h2></article>)}</>}
 </motion.div></section>
 {modal&&<dialog ref={d=>{if(d&&!d.open)d.showModal()}} onCancel={()=>open('')}><form onSubmit={e=>{e.preventDefault();const data=new FormData(e.currentTarget),v=String(data.get('value')).trim()
 if(modal==='Add rule'){edit(v.toLowerCase(),String(data.get('route')));search('')}
 if(modal==='Add subscription')store([...subs,v])
 if(modal==='Import'){save([...servers,'🌐 '+v+' NEW —']);nav(1)}
 open('');tell('Ready')}}><h2>{modal}</h2>{modal==='Welcome'?<p>Preview a connection, choose a server and set routes for each site. This demo never changes browser traffic.</p>:<label>{modal==='Add rule'?'Domain':modal==='Import'?'Demo server name · no credentials':'Provider name'}<input autoFocus required maxLength={60} name="value" pattern={modal==='Add rule'?'([a-zA-Z0-9]+[.])+[a-zA-Z]{2,}':'[A-Za-z0-9_]{1,30}'}/></label>}{modal==='Add rule'&&<select name="route"><option>Via VPN</option><option>Direct</option></select>}<footer><button type="button" onClick={()=>open('')}>Cancel</button><button className="primary">{modal==='Welcome'?'Get started':'Save'}</button></footer></form></dialog>}
 {msg&&<output>{msg}</output>}</main>
}
