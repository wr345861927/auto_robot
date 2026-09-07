"""Build editable starter task graphs; uses only Python's standard library."""
import json
import struct
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PRESETS = ROOT / 'resources' / 'presets'
NOW = datetime.now(timezone.utc).isoformat()
IMAGE_IDS = {
    'wilderness': 'wilderness', '城镇': 'town', 'close': 'close', 'close2': 'close2',
    '返回': 'back', '取消': 'cancel', '确认': 'confirm', 'search': 'search', 'search2': 'search2',
    'ice_monster': 'monster', 'ice_monster2': 'monster-selected', 'search_monster': 'search-monster',
    'assemble': 'rally', 'create_assemble': 'create-rally', 'move': 'march', '情报': 'intel',
    '被其他人集结': 'already-rallied', '治疗': 'heal', '联盟互助': 'help',
    '丰盛的招待': 'stamina-prompt', '领取体力': 'claim-stamina', '领取': 'claim', '使用': 'use',
    '洗炼': 'refine', '重新洗炼': 'refine-again', '替换': 'replace',
    'hero_icon': 'hero', '领主体力': 'lord-stamina', '属性提升': 'attribute-increase',
}

def jpeg_size(path):
    with path.open('rb') as f:
        if f.read(2) != b'\xff\xd8':
            raise ValueError(f'Not JPEG: {path}')
        while True:
            b = f.read(1)
            if not b:
                raise ValueError(f'No JPEG dimensions: {path}')
            if b != b'\xff':
                continue
            marker = f.read(1)
            while marker == b'\xff':
                marker = f.read(1)
            if marker in [b'\xd8', b'\xd9']:
                continue
            size = struct.unpack('>H', f.read(2))[0]
            if marker[0] in [0xc0, 0xc1, 0xc2, 0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf]:
                _, h, w = struct.unpack('>BHH', f.read(5))
                return w, h
            f.seek(size - 2, 1)

assets = []
for path in sorted((PRESETS / 'images').rglob('*.jpg')):
    w, h = jpeg_size(path)
    assets.append(dict(id='preset-' + IMAGE_IDS[path.stem], name=path.stem,
                       path=path.relative_to(PRESETS).as_posix(), width=w, height=h,
                       calibrated=False, createdAt=NOW))

class Graph:
    def __init__(self, id, name, description, category='subflow', variables=None, consumables=0, duration=1800):
        self.data = dict(schemaVersion=1, id='preset-' + id, name=name, description=description,
                         category=category, entryNodeId='', nodes=[], edges=[], variables=variables or {},
                         limits=dict(maxDurationSecs=duration, maxSteps=10000, maxConsumables=consumables),
                         updatedAt=NOW)
    def node(self, id, type, label, **params):
        index = len(self.data['nodes'])
        self.data['nodes'].append(dict(id=id,type=type,label=label,
             position=dict(x=(index % 4) * 260 + 60,y=(index // 4) * 170 + 60),params=params,breakpoint=False))
        if not self.data['entryNodeId']:
            self.data['entryNodeId'] = id
        return id
    def edge(self, source, target, handle='success'):
        self.data['edges'].append(dict(id=f'{source}-{handle}-{target}', source=source,target=target,sourceHandle=handle))
        return self
    def chain(self, *nodes):
        for a,b in zip(nodes,nodes[1:]): self.edge(a,b)
        return self
    def match(self, id, label, *ids, output='match', timeout=5000):
        return self.node(id,'match',label,assetIds=['preset-'+x for x in ids],threshold=0.85,
                         scales=[1],output=output,timeoutMinMs=timeout,timeoutMaxMs=timeout,pollIntervalMs=1000)
    def click(self, id, label, target='match', consumable=False):
        return self.node(id,'click',label,target=target,consumable=consumable)
    def end(self, id='done', label='完成', failed=False):
        return self.node(id,'end',label,message=label,status='failed' if failed else 'completed')
    def required_click(self, id, label, *ids, target='match', consumable=False):
        self.match(id,label,*ids,output=target)
        self.click(id+'-click','点击 · '+label,target,consumable)
        self.edge(id,id+'-click')
        self.edge(id,'failed','notFound')
        return id+'-click'

tasks=[]
def finish(g): tasks.append(g.data)

g=Graph('close-one','关闭一个弹窗','内部子流程：识别关闭、返回或取消按钮；没有命中时结束关闭循环。')
g.match('find','寻找关闭按钮','close','close2','back','cancel',timeout=1000)
g.click('tap','关闭弹窗')
g.node('stop','setVariable','关闭循环结束',name='closing',expression='false')
g.end(); g.chain('find','tap','done').edge('find','stop','notFound').edge('stop','done'); finish(g)
g=Graph('close-popups','关闭所有弹窗','最多关闭 10 层，可编辑轮次和识别图片。')
g.node('init','setVariable','开始关闭',name='closing',expression='true')
g.node('loop','loop','逐层关闭弹窗',taskId='preset-close-one',count=10,durationSecs=30,whileExpression='closing')
g.end(); g.chain('init','loop','done'); finish(g)
g=Graph('home','返回野外','关闭弹窗后，根据城镇/野外按钮判断页面并切换。')
g.node('close','subflow','关闭弹窗',taskId='preset-close-popups')
g.match('town','已经位于野外？','town',timeout=1000)
g.required_click('wild','进入野外','wilderness')
g.match('verify','验证野外页面','town')
g.end(); g.end('failed','无法确认野外页面',True)
g.chain('close','town','done').edge('town','wild','notFound').chain('wild-click','verify','done').edge('verify','failed','notFound'); finish(g)

g=Graph('use-stamina-once','使用一次体力','内部子流程：点击使用将记入耗材计数。')
g.required_click('find','体力道具使用按钮','use',consumable=True)
g.node('wait','wait','等待体力刷新',durationMs=1000)
g.end();g.end('failed','没有可用体力道具',True);g.chain('find-click','wait','done'); finish(g)
g=Graph('stamina','补充体力','免费领取优先；只有开启 useStaminaItems 且设置耗材上限时才能使用道具。',variables={'autoClaimStamina':True,'useStaminaItems':False})
g.match('prompt','是否出现体力不足','stamina-prompt',timeout=1500)
g.node('allow-claim','condition','允许领取免费体力？',expression='autoClaimStamina')
g.match('claim-tab','查找领取体力','claim-stamina',timeout=1500)
g.click('claim-tab-click','打开体力领取')
g.match('claim','查找领取按钮','claim',timeout=1500);g.click('claim-click','领取体力')
g.node('allow-use','condition','允许使用体力道具？',expression='useStaminaItems')
g.node('use','loop','使用体力道具（最多 5 次）',taskId='preset-use-stamina-once',count=5,durationSecs=30)
g.match('close','关闭体力弹窗','close2',timeout=1500);g.click('close-click','关闭体力弹窗')
g.end();g.end('failed','体力不足，任务结束',True)
g.edge('prompt','allow-claim').edge('prompt','done','notFound').edge('allow-claim','claim-tab','true').edge('allow-claim','allow-use','false')
g.chain('claim-tab','claim-tab-click','claim','claim-click','close').edge('claim-tab','allow-use','notFound').edge('claim','allow-use','notFound')
g.edge('allow-use','use','true').edge('allow-use','failed','false').edge('use','close').chain('close','close-click','done').edge('close','done','notFound');finish(g)

g=Graph('rally-once','巨兽集结 · 单轮','搜索并集结，出征后重新截图确认；遇到争抢恢复野外页面。',variables={'rallyRounds':0,'autoClaimStamina':True,'useStaminaItems':False})
g.required_click('search','打开搜索','search','search2')
g.match('selected','巨兽是否已选中','monster-selected',timeout=1000)
g.required_click('monster','选择巨兽','monster')
g.required_click('search-target','搜索巨兽','search-monster')
g.required_click('rally','发起集结','rally')
g.required_click('create','创建集结','create-rally')
g.required_click('march','出征','march')
g.match('verify','验证出征成功','intel')
g.match('taken','是否已被其他人集结','already-rallied',timeout=1000)
g.node('home','subflow','返回野外',taskId='preset-home')
g.node('stamina','subflow','检查与补充体力',taskId='preset-stamina')
g.required_click('retry-march','补充后出征','march')
g.match('verify-retry','验证再次出征','intel')
g.node('count','setVariable','累计完成轮次',name='rallyRounds',expression='rallyRounds + 1')
g.node('cooldown-check','condition','每 3 轮休息一次',expression='rallyRounds % 3 == 0')
g.node('cooldown','wait','休息 6 分钟（可配置）',durationMs=360000)
g.end();g.end('failed','未能确认巨兽集结状态',True)
g.edge('search-click','selected').edge('selected','search-target').edge('selected','monster','notFound').edge('monster-click','search-target')
g.edge('search-target-click','rally').edge('rally-click','create').edge('create-click','march').edge('march-click','verify')
g.edge('verify','count').edge('verify','taken','notFound').chain('taken','home','done').edge('taken','stamina','notFound')
g.edge('stamina','retry-march').edge('retry-march-click','verify-retry').edge('verify-retry','count').edge('verify-retry','failed','notFound')
g.edge('count','cooldown-check').edge('cooldown-check','cooldown','true').edge('cooldown-check','done','false').edge('cooldown','done');finish(g)
g=Graph('rally','巨兽集结','完成模板校准后，从当前游戏页面出发，默认集结 1 轮。','game',{'rallyRounds':0,'autoClaimStamina':True,'useStaminaItems':False})
g.node('home','subflow','返回野外',taskId='preset-home')
g.node('loop','loop','集结轮数',taskId='preset-rally-once',count=1,durationSecs=1200)
g.end();g.chain('home','loop','done');finish(g)

g=Graph('heal-once','治疗互助 · 单轮','按顺序识别治疗与联盟互助，点击后重新获取画面。')
g.match('heal','识别治疗','heal',timeout=1000);g.click('heal-click','点击治疗')
g.match('help','识别联盟互助','help',timeout=1000);g.click('help-click','点击互助')
g.node('wait','wait','轮询间隔',durationMs=1000);g.end()
g.chain('heal','heal-click','help','help-click','wait','done').edge('heal','help','notFound').edge('help','wait','notFound');finish(g)
g=Graph('heal','治疗与联盟互助','默认运行 1 分钟；治疗和互助共用设备串行队列。','game',duration=120)
g.node('loop','loop','治疗互助循环',taskId='preset-heal-once',count=60,durationSecs=60);g.end();g.chain('loop','done');finish(g)

g=Graph('refine-once','宠物洗炼 · 单轮','必须先框选两个 OCR 区域。默认两项增益总和大于 0 才替换。',consumables=1)
g.required_click('refine','洗炼/重新洗炼','refine','refine-again',consumable=True)
g.node('shield','ocr','读取盾生增益 · 待框选',roi={'x':0,'y':0,'width':0,'height':0},output='shield',numeric=True,minConfidence=0.6)
g.node('archer','ocr','读取弓穿增益 · 待框选',roi={'x':0,'y':0,'width':0,'height':0},output='archer',numeric=True,minConfidence=0.6)
g.node('condition','condition','两项增益总和大于 0',expression='shield.number + archer.number > 0')
g.required_click('replace','替换属性','replace');g.required_click('confirm','确认替换','confirm')
g.end();g.end('failed','未能确认洗炼页面',True)
g.chain('refine-click','shield','archer','condition').edge('condition','replace','true').edge('condition','done','false').edge('replace-click','confirm').edge('confirm-click','done');finish(g)
g=Graph('refine','宠物洗炼','默认洗炼 1 次、耗材上限 1 次；请校准图片及两个 OCR 区域后运行。','game',consumables=1)
g.node('loop','loop','洗炼次数',taskId='preset-refine-once',count=1,durationSecs=60);g.end();g.chain('loop','done');finish(g)

g=Graph('image-click','通用图片点击','先选择目标图片与验证图片，然后等待目标出现、点击并确认结果。','general')
g.match('find','选择要点击的图片');g.click('click','点击识别目标')
g.match('verify','选择点击后的验证图片');g.end();g.end('failed','未找到目标或验证画面',True)
g.chain('find','click','verify','done').edge('find','failed','notFound').edge('verify','failed','notFound');finish(g)
g=Graph('inspect','通用巡检','截图并识别指定区域文字，在运行记录中保存结果；可添加本地计划。','general')
g.node('screen','screenshot','保存巡检截图',output='screen')
g.node('ocr','ocr','读取巡检区域 · 待框选',roi={'x':0,'y':0,'width':0,'height':0},output='inspection',numeric=False,minConfidence=0.6)
g.end();g.chain('screen','ocr','done');finish(g)
g=Graph('repeat-body','重复操作 · 单轮','请先从设备截图选择点击位置与滑动起止点。')
g.node('click','click','点击配置坐标',x=0,y=0)
g.node('swipe','swipe','滑动配置轨迹',x1=0,y1=0,x2=0,y2=0,durationMs=400)
g.node('wait','wait','间隔 1 秒',durationMs=1000);g.end();g.chain('click','swipe','wait','done');finish(g)
g=Graph('repeat','通用重复操作','配置子流程坐标后重复点击、滑动和等待，默认执行 1 次。','general')
g.node('loop','loop','执行次数',taskId='preset-repeat-body',count=1,durationSecs=60);g.end();g.chain('loop','done');finish(g)

PRESETS.mkdir(parents=True,exist_ok=True)
(PRESETS/'assets.json').write_text(json.dumps(assets,ensure_ascii=False,indent=2),encoding='utf-8')
(PRESETS/'tasks.json').write_text(json.dumps(tasks,ensure_ascii=False,indent=2),encoding='utf-8')
print(f'Generated {len(tasks)} task graphs and {len(assets)} uncalibrated image assets.')
