# Proof that another program can drive Claude: python -I tools/protocol_probe.py <empty test folder>. Uses a little Haiku usage.
import subprocess,json,threading,sys,time,collections
cwd=sys.argv[1]
p=subprocess.Popen(['claude','-p','--input-format','stream-json','--output-format','stream-json','--verbose','--include-partial-messages','--permission-prompt-tool','stdio','--permission-mode','default','--model','haiku','--setting-sources','project'],cwd=cwd,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,encoding='utf-8')
def send(o):p.stdin.write(json.dumps(o)+'\n');p.stdin.flush()
threading.Timer(90,p.kill).start()
send({"type":"control_request","request_id":"i1","request":{"subtype":"initialize"}})
send({"type":"user","message":{"role":"user","content":"Use the Write tool to create a.txt containing hi. Then reply done."}})
c=collections.Counter()
for l in p.stdout:
  try:e=json.loads(l)
  except Exception:print('RAW',l[:200]);continue
  k=e['type']+'/'+str(e.get('subtype') or (e.get('event')or{}).get('type') or '');c[k]+=1
  if e['type']=='control_response':
    r=e['response'].get('response') or e['response'];print('INIT keys',{a:(len(b) if isinstance(b,(list,dict)) else type(b).__name__) for a,b in r.items()});print('models',json.dumps(r.get('models'))[:500])
  if e['type']=='system' and e.get('subtype')=='init':print('SYS keys',list(e))
  if e['type']=='control_request':
    print('CTRL',json.dumps(e)[:900]);send({"type":"control_response","response":{"subtype":"success","request_id":e['request_id'],"response":{"behavior":"allow","updatedInput":e['request'].get('input',{})}}})
  if e['type']=='result':print('RESULT keys',list(e),str(e.get('result'))[:80]);p.stdin.close()
print(dict(c));print('stderr',p.stderr.read()[:400]);p.wait();print('exit',p.returncode)
