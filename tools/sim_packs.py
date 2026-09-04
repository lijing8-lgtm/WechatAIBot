#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""kb_matcher 规则模拟 + 行业包 keywords 补救工具"""
import json, sys, os
sys.stdout.reconfigure(encoding='utf-8')

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
PACK_DIR = os.path.normpath(os.path.join(SCRIPT_DIR, '..', 'src-tauri', 'data', 'packs'))
SOURCES = {
    'base_common': os.path.join(PACK_DIR, 'base_common.json'),
    'ecommerce': os.path.join(PACK_DIR, 'industry_ecommerce.json'),
    'local_store': os.path.join(PACK_DIR, 'industry_local_store.json'),
    'onsite': os.path.join(PACK_DIR, 'industry_onsite.json'),
    'b2b': os.path.join(PACK_DIR, 'industry_b2b.json'),
    'edu': os.path.join(PACK_DIR, 'industry_edu.json'),
    'custom': os.path.join(PACK_DIR, 'industry_custom.json'),
    'realestate': os.path.join(PACK_DIR, 'industry_realestate.json'),
}

def score(msg, entry):
    """模拟 kb_matcher.rs:138 score_entry 规则"""
    m = msg.lower()
    q = entry['q'].lower()
    # 1) 关键词命中 (按 keywords 顺序, 首个命中即返)
    for kw in entry['keywords']:
        kl = kw.lower()
        if kl in m:
            return (1.0 if len(m) <= len(kl) * 2 else 0.9, 'kw', kl)
    # 2) q 精确 (支持 | 分隔)
    for qv in q.split('|'):
        if qv.strip() == m:
            return (1.0, 'q-exact', qv.strip())
    # 3) q 模糊子串
    for qv in q.split('|'):
        qv = qv.strip()
        if qv and qv in m:
            ratio = len(qv) / max(len(m), 1)
            return (min(0.8, 0.5 + 0.3 * ratio), 'q-fuzzy', qv)
    return (0.0, None, None)

def best_hit(msg, pools):
    """pools: [(pack_name, entries), ...]; 行业包优先"""
    best = None
    for p_idx, (name, entries) in enumerate(pools):
        for i, e in enumerate(entries):
            s, _, _ = score(msg, e)
            # 行业包 +0.001 让同分时行业包胜 (模拟 source-rank)
            adj = s + (0.001 if p_idx >= 1 else 0)
            sort_key = (adj, -i)
            if best is None or sort_key > best[0]:
                best = (sort_key, name, e['q'][:24], s)
    return best

PROBES = {
    'ecommerce': [
        '发什么快递', '能指定顺丰吗', '几天能到', '查单号',
        '加急发货', '货到付款行吗', '有色差吗', '和别家区别在哪',
        '什么时候上新', '什么时候有活动', '买两件便宜吗', '破损了',
        '少件了', '发错货了', '能换尺码吗', '能改收货地址吗',
        '优惠券能用不', '什么时候发货',
    ],
    'local_store': [
        '今天还有位吗', '明天下午能做不', '提前几天约',
        '临时来不了', '发个款式看看', '做多久', '能一起做吗',
        '能指定技师吗', '办卡多少钱', '学生打折吗', '敏感肌能做吗',
        '做完能沾水吗', '团购能用吗', '用的什么牌子', '开几年了',
    ],
    'onsite': [
        '今天能来吗', '最快多久', '明天上午', '周末来吗',
        '修多久', '不修了取消', '你们过来吗', '上门费多少',
        '检测收钱吗', '先报价不', '修完涨价不', '师傅什么人',
        '娃过敏别用药水', '发照片看看', '指定那个师傅', '开收据吗',
    ],
    'b2b': [
        '几个款凑一起拿行吗', '一件代发支持吗', '起订量最少能拿多少',
        '100件能给我什么价', '拿得多能便宜点吗', '有现货今天能发吗',
        '急单明天要能插队赶出来吗', '先寄个样品我看看版型',
        '样品钱能退吗', '能到你档口当面看货吗', '有新款目录发我一个',
        '少发了两件对一下数', '上批卖不动能换款吗',
        '能月结吗先发货后结款', '上次那批再来50件按老价格',
        '合作这么久给个实价吧', '你们是自家工厂还是二批',
    ],
    'edu': [
        '想给孩子约一节试听课', '有没有免费体验课', '试听课要不要钱',
        '一个班大概几个孩子', '零基础的跟得上进度吗',
        '是按年龄分班还是按基础分', '周六周日有班吗',
        '孩子请假了怎么补课', '寒假有没有集训班', '一节课多长时间',
        '主教老师是哪个', '能点名要某个老师吗', '学费能不能分期',
        '后面会不会有隐形消费', '老学员续费有优惠吗',
        '不想学了剩下的能退费吗', '学多久能见效',
        '教室有监控吗家长能看吗', '你们接送是怎么安排的',
        '这学期跟不上会被落下吗',
    ],
    'custom': [
        '做一个这种风格的衣柜大概多少钱', '全屋定制一套下来什么价位',
        '你们报价按投影面积还是展开', '别给我整一口价那种',
        '别人家报得比你们低不少', '有做过的实景案例吗',
        '效果图是不是要收设计费', '上门量尺收不收费',
        '我们那个小区你们接不接单', '定金一般交多少',
        '尾款是装完验收再付吗', '能不能先做完再付钱',
        '工期最快多长时间能装完', '能赶在节前完工吗',
        '装到一半想改设计怎么算', '五金件坏了过保了找谁修',
        '你们会不会做一半跑路', '质保期是几年',
    ],
    'realestate': [
        '还有没有三居的户型', '这房子对口哪个学校', '学位名额被用过没有',
        '周末能带我去实地看房吗', '带看要收钱吗', '这套总价还能再谈谈吗',
        '业主底价能让到多少', '别家便宜好多同小区那套才多少',
        '过户的税费大概要多少', '房本满五唯一吗', '首付不够贷款好批吗',
        '租房押一付三可以吗', '退押金会不会被扣钱', '我这房能卖多少钱',
        '中介费收几个点', '我想绕开你们直接找业主谈',
        '中介费能打折吗', '业主反悔不卖了怎么办',
        '交点意向金先把房锁住行吗',
    ],
}

def simulate(verbose=False):
    """返回 {pack: {correct, wrong, miss, wrong_list, miss_list}}"""
    packs = {k: json.load(open(v, encoding='utf-8'))['entries'] for k, v in SOURCES.items()}
    results = {}
    for pack_name in ['ecommerce', 'local_store', 'onsite', 'b2b', 'edu', 'custom', 'realestate']:
        pools = [('base_common', packs['base_common']),
                 (pack_name, packs[pack_name])]
        results[pack_name] = dict(correct=0, wrong=0, miss=0, 
                                   wrong_list=[], miss_list=[])
        for probe in PROBES[pack_name]:
            _, name, hit_q, s = best_hit(probe, pools)
            in_industry = name == pack_name
            if s == 0:
                results[pack_name]['miss'] += 1
                results[pack_name]['miss_list'].append(probe)
            elif in_industry:
                results[pack_name]['correct'] += 1
            else:
                results[pack_name]['wrong'] += 1
                results[pack_name]['wrong_list'].append((probe, hit_q, name))
    return results


def fix_onsite_keywords():
    """onsite 三处未命中修补"""
    fn = SOURCES['onsite']
    d = json.load(open(fn, encoding='utf-8'))
    fixes = {
        '配件要另加钱吗 会不会中途加价': [
            '修到一半说要加钱', '修到一半让我加钱', '修着修着加钱',
            '涨价', '乱收费', '临时加价', '中途加价', '配件另加钱',
        ],
        '是你们自己的师傅还是外包的': [
            '师傅是你家的吗', '是你们自己的人吗', '师傅是你们自己的吗',
            '自己人', '自己师傅', '雇的', '谁上门', '外包的吧', '临时工吗',
        ],
        '能指定上次那个师傅吗': [
            '让上次那个师傅再来', '上次来的那个师傅', '再派上次那个',
            '那个师傅', '上次那个', '指定师傅', '换个师傅', '老师傅来',
        ],
    }
    for e in d['entries']:
        if e['q'] in fixes:
            merged = []
            seen = set()
            for k in fixes[e['q']]:
                if k not in seen:
                    seen.add(k); merged.append(k)
            e['keywords'] = merged
            e['keywords'].sort(key=lambda k: -len(k))
    json.dump(d, open(fn, 'w', encoding='utf-8'), ensure_ascii=False, indent=2)


def fix_local_store_keywords():
    """local_store 学生/团购 被 base 抢修补"""
    fn = SOURCES['local_store']
    d = json.load(open(fn, encoding='utf-8'))
    fixes = {
        '有学生价吗': [
            '学生能用会员价吗', '学生证打折吗', '学生有优惠吗', '学生价多少钱',
            '学生价', '学生折扣', '学生打折',
        ],
        '美团上那个套餐能用吗': [
            '美团上买的套餐到店能用吗', '美团那个套餐', '团购券',
            '团购券能用吗', '美团买的能用吗', '点评的券能用吗',
        ],
    }
    for e in d['entries']:
        if e['q'] in fixes:
            merged = []
            seen = set()
            for k in fixes[e['q']]:
                if k not in seen:
                    seen.add(k); merged.append(k)
            e['keywords'] = merged
            e['keywords'].sort(key=lambda k: -len(k))
    json.dump(d, open(fn, 'w', encoding='utf-8'), ensure_ascii=False, indent=2)


if __name__ == '__main__':
    cmd = sys.argv[1] if len(sys.argv) > 1 else 'sim'

    if cmd == 'fix-onsite':
        fix_onsite_keywords()
        print('onsite 已补 keywords + 重排长→短')
    elif cmd == 'fix-local':
        fix_local_store_keywords()
        print('local_store 已补 keywords + 重排长→短')
    elif cmd == 'fix-all':
        fix_onsite_keywords()
        fix_local_store_keywords()
        print('已修补 onsite + local_store')
    elif cmd == 'sim':
        r = simulate(verbose=True)
        for pack, d in r.items():
            total = d['correct'] + d['wrong'] + d['miss']
            print(f'{pack}: {d["correct"]}/{total} 正确 ({100*d["correct"]/total:.0f}%)  '
                  f'被base抢 {d["wrong"]}  未命中 {d["miss"]}')
            if d['wrong_list']:
                for p, q, n in d['wrong_list']:
                    print(f'  [base抢] "{p}" -> "{q}" ({n})')
            if d['miss_list']:
                for p in d['miss_list']:
                    print(f'  [未命中] "{p}"')
    else:
        print(f'unknown cmd: {cmd}')