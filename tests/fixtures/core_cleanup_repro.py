#!/usr/bin/env python3
"""Exercise official Core startup with harmless mocked firewall helpers in a netns."""
import argparse
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time

HELPER = '''#!/usr/bin/python3
import json,os,sys,time
from pathlib import Path
args=sys.argv[1:]
with Path(os.environ['HELPER_CALLS']).open('a') as out:
 out.write(json.dumps({'pid':os.getpid(),'tool':Path(sys.argv[0]).name,'args':args})+'\\n')
if os.environ['HELPER_MODE']=='stall' and args==['-t','raw','-D','OUTPUT','-m','mark','--mark','0x60000000/0x60000000','-j','NOTRACK']:
 time.sleep(60)
sys.exit(1)
'''


def probe(port):
    try:
        with socket.create_connection(('127.0.0.1', port), timeout=.15) as s:
            s.sendall(b'\x05\x01\x00')
            return s.recv(2) == b'\x05\x00'
    except OSError:
        return False


def exercise(binary, mode, output):
    with tempfile.TemporaryDirectory(prefix='core-cleanup-') as folder:
        root = Path(folder)
        mock = root / 'bin'
        mock.mkdir()
        for name in ['iptables', 'ip6tables', 'nft']:
            path = mock / name
            path.write_text(HELPER)
            path.chmod(0o700)
        with socket.socket() as s:
            s.bind(('127.0.0.1', 0))
            port = s.getsockname()[1]
        config = {'log': {'level': 'debug'},
                  'inbounds': [{'type': 'mixed', 'tag': 'probe', 'listen': '127.0.0.1', 'listen_port': port}],
                  'outbounds': [{'type': 'direct', 'tag': 'direct'}], 'route': {'final': 'direct'}}
        (root / 'config.json').write_text(json.dumps(config))
        env = dict(os.environ, PATH=str(mock) + ':/usr/bin:/bin', HELPER_MODE=mode,
                   HELPER_CALLS=str(root / 'calls.jsonl'))
        start = time.monotonic()
        ready = False
        with (output / (mode + '.log')).open('wb') as log:
            p = subprocess.Popen([str(binary), 'run', '-c', str(root / 'config.json')],
                                 env=env, stdout=log, stderr=log, start_new_session=True)
            try:
                deadline = start + 7
                while p.poll() is None and time.monotonic() < deadline:
                    if probe(port):
                        ready = True
                        break
                    time.sleep(.05)
                elapsed = round(time.monotonic() - start, 3)
                calls = [json.loads(line) for line in (root / 'calls.jsonl').read_text().splitlines()] if (root / 'calls.jsonl').exists() else []
                p.terminate()
                try:
                    p.wait(timeout=1)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait(timeout=1)
                survivors = [x for x in calls if Path('/proc') .joinpath(str(x['pid'])).exists()]
            finally:
                try:
                    os.killpg(p.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                p.wait(timeout=2)
        result = {'mode': mode, 'ready': ready, 'elapsed_sec': elapsed, 'exit': p.returncode,
                  'calls': calls, 'helpers_after_core_exit': survivors}
        (output / (mode + '.json')).write_text(json.dumps(result, indent=2))
        return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binary', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    parent_netns = os.environ.get('TACHYON_REPRO_PARENT_NETNS')
    if parent_netns is None:
        env = dict(os.environ, TACHYON_REPRO_PARENT_NETNS=os.readlink('/proc/self/ns/net'))
        raise SystemExit(subprocess.run(['unshare', '--user', '--map-root-user', '--net', sys.executable,
                                        str(Path(__file__).resolve()), str(args.binary), str(args.output)], env=env).returncode)
    assert os.readlink('/proc/self/ns/net') != parent_netns, 'Network namespace was not isolated'
    subprocess.run(['/usr/sbin/ip', 'link', 'set', 'lo', 'up'], check=True)
    args.binary.chmod(0o700)
    args.output.mkdir(parents=True, exist_ok=True)
    for mode in ['absent', 'stall']:
        result = exercise(args.binary.resolve(), mode, args.output)
        print(json.dumps(result), flush=True)


if __name__ == '__main__':
    main()
