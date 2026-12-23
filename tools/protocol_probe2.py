# Tests the rest of the protocol: python -I tools/protocol_probe2.py <empty test folder> <claude exe> <log file>
# Deny, model/mode switch, question, plan approval, image, background task, rewind, interrupt. Uses a little Haiku usage.
import subprocess, json, threading, sys, os, queue, time, zlib, struct, base64
cwd, exe, log = sys.argv[1:4]
env = {k: v for k, v in os.environ.items() if not k.startswith(('CLAUDE', 'ANTHROPIC_'))}
env.update(DISABLE_AUTOUPDATER='1', CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING='1')
p = subprocess.Popen([exe, '-p', '--input-format', 'stream-json', '--output-format', 'stream-json', '--verbose',
    '--include-partial-messages', '--replay-user-messages', '--permission-prompt-tool', 'stdio', '--permission-mode', 'default',
    '--model', 'haiku', '--setting-sources', 'project'], cwd=cwd, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
    stderr=open(log + '.err', 'w'), text=True, encoding='utf-8')
threading.Timer(400, p.kill).start()
out, q, n = open(log, 'w', encoding='utf-8'), queue.Queue(), 0
def read():
    for l in p.stdout:
        out.write(l); out.flush()
        try: q.put(json.loads(l))
        except ValueError: print('RAW', l[:200])
    q.put(None)
threading.Thread(target=read, daemon=True).start()
def send(o):
    out.write('>>' + json.dumps(o) + '\n'); p.stdin.write(json.dumps(o) + '\n'); p.stdin.flush()
def short(o, m=500): return json.dumps(o)[:m]
def control(sub, **kw):
    global n; n += 1; rid = f'c{n}'
    send({'type': 'control_request', 'request_id': rid, 'request': {'subtype': sub, **kw}})
    end = time.time() + 30
    while time.time() < end:
        try: e = q.get(timeout=30)
        except queue.Empty: break
        if e is None: print(sub, 'PROCESS ENDED'); return
        if e['type'] == 'control_response' and e['response']['request_id'] == rid:
            print('  control', sub, '->', short(e['response'], 700 if sub != 'initialize' else 60)); return e['response']
    print('  control', sub, 'NO ANSWER')
def turn(name, content, answer, on_event=None):
    print('==', name); send({'type': 'user', 'message': {'role': 'user', 'content': content}}); uid = None
    while True:
        try: e = q.get(timeout=120)
        except queue.Empty: print('  TIMEOUT'); return uid
        if e is None: print('  PROCESS ENDED'); return uid
        t, s = e['type'], e.get('subtype')
        if on_event: on_event(e)
        if t == 'user' and e.get('isReplay') and not uid: uid = e.get('uuid')
        if t == 'control_request':
            r = e['request']; print('  ASK', short(r, 900)); a = answer(r); print('  ANSWER', short(a, 300))
            send({'type': 'control_response', 'response': {'subtype': 'success', 'request_id': e['request_id'], 'response': a}})
        elif t == 'system' and s != 'init' or t == 'rate_limit_event': print('  ', short(e, 420))
        elif t == 'control_response': print('  late control', short(e, 300))
        elif t == 'result':
            print('  RESULT', s, e.get('is_error'), e.get('terminal_reason'), 'cost', e.get('total_cost_usd'), repr(e.get('result'))[:200]); return uid
allow = lambda r: {'behavior': 'allow', 'updatedInput': r['input']}
deny = lambda r: {'behavior': 'deny', 'message': 'The user said no.'}
def png():
    raw = b''.join(b'\0' + b'\xff\0\0' * 64 for _ in range(64)); c = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
    return base64.b64encode(b'\x89PNG\r\n\x1a\n' + c(b'IHDR', struct.pack('>IIBBBBB', 64, 64, 8, 2, 0, 0, 0)) + c(b'IDAT', zlib.compress(raw)) + c(b'IEND', b'')).decode()
control('initialize')
time.sleep(3); print('after initialize alone, queued:', [e and e['type'] for e in list(q.queue)])
f = os.path.join(cwd, 'a.txt')
turn('deny', 'Use the Write tool to create a.txt containing hi. If refused, just reply "refused".', deny); print('  file exists', os.path.exists(f))
uid = turn('write', 'Now the user agrees: use the Write tool to create a.txt containing hi. Then reply done.', allow); print('  file exists', os.path.exists(f), 'uuid', uid)
control('rewind_files', user_message_id=uid, dry_run=True); control('rewind_files', user_message_id=uid); print('  file exists after rewind', os.path.exists(f))
def ans(r):
    if r['tool_name'] != 'AskUserQuestion': return allow(r)
    return {'behavior': 'allow', 'updatedInput': {**r['input'], 'answers': {x['question']: x['options'][-1]['label'] for x in r['input']['questions']}}}
turn('question', 'Use the AskUserQuestion tool to ask me to pick red or blue. Then reply with only my pick.', ans)
turn('image', [{'type': 'text', 'text': 'What colour is this image? One word.'}, {'type': 'image', 'source': {'type': 'base64', 'media_type': 'image/png', 'data': png()}}], allow)
turn('background', 'Use the Bash tool with run_in_background true to run "sleep 8; echo finished". Reply started and end your turn.', allow)
end = time.time() + 25
while time.time() < end:
    try: e = q.get(timeout=5)
    except queue.Empty: continue
    if e is None: break
    if e['type'] != 'stream_event': print('  later', short(e, 350))
    if e['type'] == 'result': break
control('set_permission_mode', mode='plan')
turn('plan', 'Plan a one-line file b.txt containing hello. No exploring, no questions: write the plan and call ExitPlanMode at once. After approval write the file and reply done.', allow)
print('  b.txt', os.path.exists(os.path.join(cwd, 'b.txt')))
control('set_permission_mode', mode='default'); control('set_model', model='sonnet'); control('set_model', model='haiku')
control('get_context_usage'); control('mcp_status'); control('no_such_thing')
state = {'n': 0}
def stop(e):
    if e['type'] == 'stream_event' and e['event']['type'] == 'content_block_delta':
        state['n'] += 1
        if state['n'] == 5: send({'type': 'control_request', 'request_id': 'stop', 'request': {'subtype': 'interrupt'}})
turn('interrupt', 'Write a 600 word story about a robot.', allow, stop)
turn('after interrupt', 'Reply with only: ok', allow)
p.stdin.close(); p.wait(20); print("exit", p.returncode, flush=True)
os._exit(0)
