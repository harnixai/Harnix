# 商店接口（`store.harnix.app`）

[English](store-api.en.md)

这份文档是 Harnix 商店与云服务的接口规格：**客户端今天实际读写的**一律以 `harnix-pkg` 的代码为准（`crates/pkg/src/store.rs`、`signature.rs`、`publish.rs`），
写成「已实现」；云服务要提供、客户端还没用到的接口集中在 §11「规划」，每条标「规划」，没有代码，也不由测试核对。
扩展包的格式、信任等级与安装流程在 [扩展包](harnix-ext-package.md)（§7 信任、§8 签名、§9 商店与同意），这里不重复，只讲商店这一侧的线上格式。

文档里的 JSON 样例由 `crates/pkg/tests/store_api.rs` 核对：标 `json index`、`json signature-block`、`json signed-bytes`、`json rotating`、`json signatures-file` 的样例由客户端用的类型读、验、写回；
标 `json planned` 的只核对是合法 JSON。中英两份的样例必须相同，不同则测试失败。

关键词「必须」「应当」「可以」按 RFC 2119 的意思用：「必须」是不照做客户端就拒或出错，「应当」是照做才能得到文档说的效果。

## 1. 总览

商店是**一个静态的目录** `index.json` 加上目录里列出的包文件，没有别的在线接口（已实现的部分）：

```
https://store.harnix.app/index.json                              目录，签名，会过期
https://store.harnix.app/packages/<id>-<version>.<engine>.hxext   包（目录里的相对地址；下面 §3.4）
```

| 对象 | 是什么 | 谁写 | 谁读 |
|---|---|---|---|
| 目录 `index.json`（§3） | 包、版本、每个引擎一份的包、撤销、签发时间与序号，整份由商店签名 | 商店（`harnix-pack index` / `sign-index`） | 每个 Harnix 客户端，每次问都重读 |
| 条目（§3.2–§3.4） | 目录里的包、版本、产物 | 同上，从 `.hxext` 里的清单与签名生成 | 同上 |
| 签名块（§4） | 商店对整份目录的 ed25519 签名（换钥期间几把钥各签一份，§4.1） | 商店 | 同上 |
| 吊销表（§6） | 版本的 `revoked`、包的 `min_version`，在目录里，被目录的签名盖住 | 商店 | 同上 |
| 包 `.hxext`（§7） | 一个 zip，带自己的 `SIGNATURES`（发布者签、商店副署） | 发布者、商店 | 客户端下载后再验一遍 |

两层信任互不替代：**目录的签名**保证「这份清单是商店发的、没过期」，**包自己的 `SIGNATURES`** 保证「这个包就是商店副署的那个」。
目录里的 `capabilities`、`signatures` 只是在下载之前给人看，客户端从不据此放行（§8）。

## 2. 传输

已实现，`crates/pkg/src/store.rs` 的 `Store`：

- **方法**：只有 `GET`，不带请求体、不带认证头、不发条件请求（不发 `If-None-Match` 等）、不重试。
- **协议**：`https://`；或 `file://`（本机的一个目录，测试与镜像用，目录一样要签名）。`http://` 与别的协议整个拒。
- **重定向**：只跟到 `https://`，至多 5 次；跳到 `http://` 或超过次数都出错（reqwest 缺省会从 `https://` 跟到 `http://`，这里显式换掉了）。
- **超时**：一次请求（含读完正文）120 秒。
- **大小**：目录至多 16 MiB，包至多 256 MiB（与解包上限同一个数）。有 `Content-Length` 且超限直接拒；没有就边读边数，超限就放弃。
- **状态码**：只认 2xx；别的状态码是错误（§9），不区分 404 与 5xx，也不读错误响应的正文。
- **缓存**：客户端进程不缓存，每次问（`catalog`、`install`、`update`）都重读目录。服务端应当对 `index.json` 设短的 `Cache-Control`（建议 `max-age` 不超过 300 秒），
  对包文件设 `immutable`；客户端对 `ETag`、`Last-Modified` 都不用。
- **类型**：服务端应当给 `index.json` 答 `Content-Type: application/json`；客户端不查它，只读字节。
- **编码**：目录是 UTF-8 的 JSON 文本（RFC 8259）；键序、空白不限（签名对的是规范形式，§4）。

## 3. 目录 `index.json`

已实现：`harnix_pkg::store::Index`、`CatalogPackage`、`CatalogVersion`、`Artifact`、`CatalogSignature`。

### 3.1 样例

下面的样例用 §4.3 写的样例钥匙签名，`expires` 是 2026-12-13；测试在这个时刻之前验它、在它之后拒它。

```json index
{
  "format": "harnix-store-index@1",
  "name": "Harnix Store",
  "issued": "2026-11-29T00:00:00Z",
  "sequence": 42,
  "expires": "2026-12-13T00:00:00Z",
  "packages": [
    {
      "id": "acme.notes",
      "title": "Notes",
      "publisher": "acme",
      "description": "Notes for sessions",
      "min_version": "1.1.0",
      "versions": [
        {
          "version": "1.0.0",
          "harnix_api": 3,
          "capabilities": {
            "net": [],
            "env": [],
            "storage_mb": 0,
            "calls": [],
            "fs": []
          },
          "signatures": {
            "publisher": "1111111111111111111111111111111111111111111111111111111111111111",
            "store": "2222222222222222222222222222222222222222222222222222222222222222"
          },
          "revoked": "the notes were readable by other extensions",
          "artifacts": {
            "*": {
              "url": "packages/acme.notes-1.0.0.hxext",
              "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
              "size": 8120
            }
          }
        },
        {
          "version": "1.2.0",
          "harnix_api": 3,
          "capabilities": {
            "net": [
              "api.acme.com"
            ],
            "env": [
              "ACME_TOKEN"
            ],
            "storage_mb": 10,
            "calls": [
              "kv.get",
              "kv.set"
            ],
            "fs": []
          },
          "signatures": {
            "publisher": "1111111111111111111111111111111111111111111111111111111111111111",
            "store": "2222222222222222222222222222222222222222222222222222222222222222"
          },
          "artifacts": {
            "wasmtime-50.0.3+aarch64-apple-darwin+bcbed0091835": {
              "url": "packages/acme.notes-1.2.0.hxext",
              "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
              "size": 412345
            },
            "wasmtime-50.0.3+x86_64-unknown-linux-gnu+bcbed0091835": {
              "url": "packages/acme.notes-1.2.0.hxext",
              "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
              "size": 412345
            }
          }
        }
      ]
    }
  ],
  "signature": {
    "key": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
    "signature": "4805d73db34113b1b3d56fdfbfe4f12a02be4f79fd28a1f0216a15c3a92e4acce8522310bc81b67c6b8d3ffdd5bf6bd7489286d430383d3e39e54efe72924c0a"
  }
}
```

### 3.2 目录（根对象）

| 字段 | 类型 | 必需 | 含义 |
|---|---|---|---|
| `format` | 字符串 | 是 | 必须是 `harnix-store-index@1`，不是就拒（§10） |
| `name` | 字符串 | 否 | 商店的名字，只给人看 |
| `issued` | 字符串 | 否 | 签发时间，写法同 `expires`；写了就必须读得了，只给人看（§5） |
| `sequence` | 整数 | 否 | 商店每签一份目录就加大的序号，不超过 2^53 − 1；客户端拒比见过的小的（§5） |
| `expires` | 字符串 | **是**（缺了就拒） | 这份目录信到什么时候，`YYYY-MM-DDTHH:MM:SSZ`，UTC，只有这一种写法（§5） |
| `packages` | 数组，元素是包条目 | 否（缺省空） | 商店上的包 |
| `signature` | 对象，§4.1 | **是**（缺了就拒；只有 `signatures` 也读） | 商店对其余全部内容的签名 |
| `signatures` | 数组，元素是 §4.1 的签名块 | 否 | 换钥期间几把商店钥各自的签名（§4.1） |

### 3.3 包条目与版本条目

包条目（`packages[]`）：

| 字段 | 类型 | 必需 | 含义 |
|---|---|---|---|
| `id` | 字符串 | 是 | 包 id，`<发布者>.<名字>`，同一份目录里必须唯一（重复时客户端取第一个） |
| `title` | 字符串 | 否 | 显示名 |
| `publisher` | 字符串 | 是 | 发布者 id，应当与清单的 `[extension] publisher` 一致（客户端装的时候对包里的清单与签名再核） |
| `description` | 字符串 | 否 | 一句话说明 |
| `min_version` | 字符串，semver | 否 | 商店只支持这个版本及以后（§6） |
| `versions` | 数组，版本条目 | 否（缺省空） | 这个包的各个版本，同一个 `version` 必须只出现一次（重复时取第一个） |

版本条目（`packages[].versions[]`）：

| 字段 | 类型 | 必需 | 含义 |
|---|---|---|---|
| `version` | 字符串，`x.y.z[-预发布][+构建]` | 是 | 版本号，按 semver 比较（§8.2） |
| `harnix_api` | 整数 | 是 | 包为哪个扩展包接口写的（清单的 `[extension] harnix_api`），§10.2 |
| `capabilities` | 任意 JSON | 否 | 清单要的能力，如 `{"net":[…],"env":[…],"storage_mb":10,"calls":[…],"fs":[…]}`，只给目录页在下载前显示 |
| `signatures` | 任意 JSON | 否 | 这个版本签名的钥，如 `{"publisher":"<钥>","store":"<钥>"}`，同样只给人看 |
| `revoked` | 字符串 | 否 | 商店撤了这个版本，字符串是理由（空串也算撤）；`null` 或不写是没撤 |
| `artifacts` | 对象：引擎指纹 → 产物 | 否（缺省空） | 每个引擎一份的包；没有组件的包用键 `"*"`，对任何引擎 |

产物（`artifacts` 的值）：

| 字段 | 类型 | 必需 | 含义 |
|---|---|---|---|
| `url` | 字符串 | 是 | 包的地址，相对目录的地址（§3.4），或绝对的 `https://` |
| `sha256` | 字符串，64 位十六进制 | 是 | 整个 `.hxext` 文件的 sha256，客户端比对时不分大小写 |
| `size` | 整数，字节 | 否 | 文件大小，只给人看，客户端不据此判断（上限另按 §2） |

引擎指纹是客户端的 WebAssembly 引擎与目标的标识，形如 `wasmtime-50.0.3+aarch64-apple-darwin+bcbed0091835`，`harnix-pack fingerprint` 打印本机的。
一个 `.hxext` 可以装着多个引擎的编译产物，这时目录里这些引擎的产物指向同一个 `url`。客户端先找自己引擎的指纹，没有再找 `"*"`，都没有就报错并列出商店有的引擎（§9）。

### 3.4 地址的布局

- 目录在 `https://store.harnix.app/index.json`（内置缺省，`harnix_pkg::store::DEFAULT_STORE`；产品可在 profile 的 `[ext.packages] store` 换成自己的商店）。
- 产物的 `url` 按 RFC 3986 相对**目录的地址**解析：`packages/acme.notes-1.2.0.hxext` 解析成 `https://store.harnix.app/packages/acme.notes-1.2.0.hxext`；
  写成绝对的 `https://cdn.example.com/…` 也行（包放在 CDN 上）。解析出来应当是 `https://`：客户端检查协议是 `https` 或 `file`，且目录经 `https://` 取得时，产物只接受 `https://`（`file://` 只在目录本身来自本机的 `file://` 时可用，测试与镜像），不限主机，
  因为目录是商店签的，主机由商店定；云服务的目录只写 `https://`。
- `harnix-pack index` 写的约定：所有包在目录旁的 `packages/` 下，文件名 `<id>-<version>[.<engine>].hxext`，一个文件含多个引擎时，这些引擎的 `url` 相同。
- 版本与文件之间没有别的接口：没有列表、搜索、分页、按 id 取，也没有 `latest` 的别名；客户端读完整份目录自己选。

## 4. 目录的签名

已实现：`Index::verify`、`sign_catalog`、`sign_catalog_with`。

### 4.1 签名块

```json signature-block
{
  "key": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
  "signature": "4805d73db34113b1b3d56fdfbfe4f12a02be4f79fd28a1f0216a15c3a92e4acce8522310bc81b67c6b8d3ffdd5bf6bd7489286d430383d3e39e54efe72924c0a"
}
```

| 字段 | 类型 | 含义 |
|---|---|---|
| `key` | 字符串，64 位十六进制 | 签名的 ed25519 **公钥**（32 字节） |
| `signature` | 字符串，128 位十六进制 | ed25519 签名（64 字节） |

这个对象是封闭的：多一个字段，客户端就读不了（`signature` 不读，目录被拒，§9）。

**几把钥（`signatures`）**：商店换钥期间，目录根上另有 `signatures`，是签名块的数组，每把钥一个，每一个签的都是去掉 `signature` 与 `signatures` 之后的目录（§4.2）。
`signature` 照写（用第一把钥），它签的是去掉 `signature` 本身、**带着 `signatures`** 的目录，所以只读 `signature` 的客户端照旧验得过。
客户端在 `signature` 与 `signatures` 里找自己带着的钥，有一把验得过就信（§8.1）。只有一把钥时不写 `signatures`。
下面的样例由 §4.3 的样例钥匙与第二把样例钥（种子是 32 个字节 `08`）各签一份，带一把就信它：

```json rotating
{
  "format": "harnix-store-index@1",
  "issued": "2026-11-29T00:00:00Z",
  "sequence": 42,
  "expires": "2026-12-13T00:00:00Z",
  "packages": [],
  "signatures": [
    {
      "key": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
      "signature": "3cce7acd6f612a477d09810a0448255745c583bb09f38b5d765958446b0b4754d93503b677e80a836899bba147c78ec236440a5b1a2988a0982fa5106ec50305"
    },
    {
      "key": "1398f62c6d1a457c51ba6a4b5f3dbd2f69fca93216218dc8997e416bd17d93ca",
      "signature": "b595348a9088969c6e11fe025ad9ff2fddb3309d4cf150935882bc934c05f80fe99fdbc3d54b44e04b0b38da1c8246027effe1bb04d870dddf59bab5f90d4c0a"
    }
  ],
  "signature": {
    "key": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
    "signature": "91c3dce2627d96dd5468c5dac3bef5c99362a2247a8d359c8018b756507f0d20229fc9c7093164e87f2a6144cd58de85f755dac7e23b8bfd85e25d9329d42a0f"
  }
}
```

### 4.2 签名覆盖什么

签的是下面这串字节：

```
harnix-store-index@1 catalog⏎
<规范形式的目录，去掉顶层的 signature>
```

`⏎` 是一个换行（`\n`，0x0A）。规范形式（一种写法，使两端的 JSON 库怎么排键都得到同样的字节）：

1. 取整份目录的 JSON 值，**去掉顶层的 `signature`**（`signatures` 里的签名另去掉 `signatures`，§4.1），其余全部留着，包括客户端不认识的字段（§10.3）；
2. 对象的键按 **UTF-8 字节序**升序排；数组保持原序；
3. 不写任何空白（冒号、逗号前后都没有）；
4. 字符串按 JSON 写法转义，**只转义**必须转义的：`"` → `\"`，`\` → `\\`，`\b \f \n \r \t`，其余小于 0x20 的控制字符写成 `\u00xx`（小写十六进制）；
   `/`、非 ASCII 字符、0x7F 都**不**转义，原样写 UTF-8；
5. 数字必须是整数（目录里只有 `harnix_api`、`size`、`storage_mb`、`sequence` 这些），写成不带符号、小数点、指数、前导零的十进制，且不超过 2^53 − 1；
   布尔、`null` 照字面写 `true`、`false`、`null`。

对这串字节做 ed25519（RFC 8032，纯 EdDSA，不预哈希），公钥与签名都写成小写十六进制。

下面是一个最小的例子（`bytes` 是被签的字节，`⏎` 在 JSON 里写作 `\n`），钥匙是 §4.3 的样例钥匙；测试用与代码无关的另一份实现按上面的规则重算它：

```json signed-bytes
{
  "catalog": {
    "format": "harnix-store-index@1",
    "expires": "2026-12-13T00:00:00Z",
    "packages": []
  },
  "bytes": "harnix-store-index@1 catalog\n{\"expires\":\"2026-12-13T00:00:00Z\",\"format\":\"harnix-store-index@1\",\"packages\":[]}",
  "signature": "895dd40753fbffb399c8044d934fe99d3457dc6121c539027c838a5acc6c2d922dd126a789d79ba82b7d98f15e4d73243d7cf5a2411c6825f967cea92842c00e"
}
```

### 4.3 样例钥匙

文档里的样例用一把公开的钥匙签名，**它不是任何商店的钥匙，客户端不信它**：种子是 32 个字节 `07`（十六进制 `0707…07`），公钥是

```
ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c
```

实现云服务的签名端时，可以先用它对一遍样例：同一个种子、同样的规则，得到同样的签名（ed25519 是确定的）。

### 4.4 谁的钥匙算数

客户端带着一张商店公钥的表（`harnix_pkg::store::STORE_KEYS`，现在一把），目录的 `signature.key` 或 `signatures` 里的一把必须在这张表里；profile 不能往里加（它只能写受信发布者）。
这把钥匙同时是**副署包**的钥匙：包里 `SIGNATURES` 的 `store.key` 也要在同一张表里，包才是 `store` 等级。
换钥分两步：新版 Harnix 先同时带新旧两把钥；过渡期商店用两把钥签目录（`signatures`，旧钥在前，它也是 `signature`），带旧钥的老客户端与带新钥的新客户端都信；老客户端都升级之后再只用新钥。吊销一把钥目前只能发新版 Harnix（§11.4）。

## 5. 过期与时钟

已实现。

- `expires` 之前才信：客户端用**本机的挂钟**（`SystemTime::now()`）判断，`now >= expires` 就拒（`expires` 这一秒本身已过期）。没有时钟偏差的容忍，也不检测本机时钟被调回。
- 写法只有 `YYYY-MM-DDTHH:MM:SSZ`：四位年（不早于 1970）、两位月日时分秒、`T` 与 `Z` 大写、必须是 UTC；
  没有小数秒、没有 `+00:00`、没有只写日期；不存在的日子（2 月 30 日）也拒，不会顺延成别的日期。读不了的 `expires` 与缺了一样（§9）。
- 缺省的有效期是 **14 天**（`harnix-pack index` 与 `sign-index` 的 `--days`，缺省 `harnix_pkg::publish::CATALOG_VALID`）：够长，手工发布的商店不会一周后被拒；够短，旧目录冒充不了太久。
- **商店应当**在 `expires` 之前重签、重发（建议过了有效期的一半就重发），即使目录内容没变：目录一过期，所有客户端的商店页签、`install`、`update` 都停。
- **新鲜度**：目录带 `issued`（签发时间）与 `sequence`（商店每签一份就加大的整数；`harnix-pack index`、`sign-index` 写，缺省取上一份加一）。
  客户端把每个商店见过的最大 `sequence` 按商店地址记在用户的状态目录（`<状态目录>/ext/packages/data/store-sequence.json`），重启后还在；之后读到更小的就拒（`store catalog older than one already seen`），
  见过带 `sequence` 的目录之后，不带的也拒（它只能是更早的）。一个商店从没给过 `sequence` 时，不带的目录照旧接受。`issued` 只核对读得了、给人看，新旧只看 `sequence`。
- 所以中间人（CDN、镜像）不能把一份**较旧但未过期**的目录发给**读过更新目录**的客户端；但一个第一次读这个商店的客户端（或清了状态目录的）只有 `expires` 这一道界限：
  撤销要紧的商店仍应当用短一点的有效期（`--days`），代价是更勤地重签。

## 6. 吊销表

已实现。吊销没有单独的文件，就是目录里的两种字段，由目录的签名盖住，所以中间人**删不掉**一条撤销，只能把整份目录换成更旧的（§5）。

- **版本被撤**：版本条目的 `revoked: "<理由>"`。
- **版本太旧**：包条目的 `min_version`：比它旧的版本（semver 比较）按撤销处理，理由是「the store supports `<id>` from <min> on」。目录里没列的版本也按 `min_version` 判断（装在客户端上的旧版本可能已从目录里撤下）。

客户端对这两种一视同仁（`CatalogPackage::withdrawn`）：

- 不再从商店装它：不管是点名还是不点名（`install`、`update` 带 `version` 也不行，答 `REFUSED`）；
- 不给「最新」：在剩下的版本里选最新；
- 已经装着的：`catalog` 的那一行带 `installed_revoked`（理由），安装记录也记下来（`packages.list` 的 `revoked`），但**不会自动停掉**——停不停由人定。

撤销要等客户端下一次读目录才生效：客户端每次都重读，所以生效时间是商店发出新目录的那一刻，加上 CDN 的缓存。撤销了再取消撤销，就是把字段拿掉再重签。

## 7. 包下载

已实现，`Store::download`：

1. `GET` 产物的 `url`（§2 的传输规则，上限 256 MiB）；
2. 对整个文件算 sha256，与产物的 `sha256` 比（不分大小写）；不符就拒，说清两边的值（§9），不写盘；
3. 通过了才写到暂存目录，之后由安装流程对**包自己的 `SIGNATURES`** 验签、算 digest、解包（扩展包 §8、§9）。

所以 CDN 或镜像换了包字节，第 2 步就拒；商店签错了目录里的 sha256，第 3 步还有包自己的签名。

## 8. 客户端怎么验、怎么选

### 8.1 验目录（`Index::verify`，顺序固定）

1. 读成 JSON；读不了就拒；
2. 取出顶层的 `signature` 与 `signatures`；两个都没有就拒；
3. 它们能读成 §4.1 的签名块（`signatures` 是签名块的数组）；读不了就拒；
4. 每个 `key` 是十六进制的 32 字节公钥，并且至少一把在客户端带的商店公钥里；不是就拒；
5. 用带着的钥验各自签的字节（§4.1、§4.2）；有一个对就过，一个都不对就拒；
6. 整份读成目录，`format` 必须是 `harnix-store-index@1`；
7. `expires` 能读，且 `now < expires`；否则拒；
8. 有 `issued` 就要读得了；
9. （`Store::index`，记着见过的序号时，产品里总是）`sequence` 不小于这个商店见过的最大值，见过之后不能没有；比见过的大就记下来（§5）。

任何一步失败，**整份目录都不用**：不会退回「没验的也先显示」。

### 8.2 选版本（`Store::resolve`）

- **点名**（`install {id, version}`）：包要在目录里；版本要在包里；它的 `harnix_api` 要在客户端认的范围里（§10.2）；它不能是被撤的或老于 `min_version`（§6）；之后才找产物。每一步失败各有一条错误（§9）。
- **不点名**：在 `harnix_api` 在范围内、且没被撤的版本里取 **semver 最大**的。预发布版本（`1.3.0-rc.1`）与别的版本一视同仁：它若是最大的，就被选；商店不想让它被当成最新，就别把它放进目录。
- **版本比较**：核心 `x.y.z` 按数字比（`1.10.0` 大于 `1.2.0`），有预发布的小于没有的，预发布的各段依次比（数字小于字母串），构建元数据（`+…`）忽略。核心里不是数字的段按 0。
- **找产物**：先找客户端引擎的指纹，再找 `"*"`；都没有就报错，写明商店有哪些引擎（升级 Harnix，或等商店为这个版本编出来）。

## 9. 错误怎么报

目录的错误是**客户端**生成的，不是服务端答的：商店这边只有 HTTP 状态码。客户端把下面每一种变成一条文字消息，以 JSON-RPC 的 `REFUSED`（-31000）答给调用方
（`packages.catalog`、`install`、`update`），消息原样给人看。设置里的「商店」页签在**连不上**时（没有立起来、域名不通、断网）写「商店即将上线」，其余的错照样显示。

| 情形 | 客户端的消息（节选） | 服务端该怎么避免 |
|---|---|---|
| 连不上，超时 | `the store did not answer (<url>): …` | — |
| 不是 2xx | `the store answered <状态> for <url>` | 目录与包都答 200 |
| 超过大小 | `<url> is larger than <n> MiB` | 目录 ≤ 16 MiB，包 ≤ 256 MiB |
| 重定向到 `http://` / 太多次 | `the store redirected to …, and a store is read over https:// only` / `…more than 5 times` | 只重定向到 `https://`，至多 5 次 |
| 协议不对 | `` `<url>` is <协议>://, and a store is https:// (or file:// on this machine) `` | — |
| 目录不是 JSON / 不合结构 | `the store's index does not read: …` | — |
| 没有签名 | `the store's catalog is not signed, and a catalog is believed only as its store signed it` | 一定要签 |
| 签名块读不了 | `the store's catalog signature does not read: …` / `the store's catalog signatures do not read: …` | 签名块只有 `key`、`signature`；`signatures` 是它们的数组 |
| 钥不是客户端带的 | `the store's catalog is signed by a key this Harnix does not carry (<钥>, …)` | 用客户端带的商店钥签（§4.4） |
| 签名对不上 | `the store's catalog signature does not verify: it is not the catalog the store signed` | 签的字节照 §4.2；目录传输中不被改动 |
| 格式不是 `@1` | `the store's index is `<format>`, and this Harnix reads `harnix-store-index@1`` | 见 §10.1 |
| 没有或读不了 `expires` | `the store's catalog has no expiry it can be held to (`expires`: …)` | 写 `YYYY-MM-DDTHH:MM:SSZ` |
| 过期 | `the store's catalog expired at <时刻>: the store has not published a fresh one, or this is an old copy of it` | 在过期前重签重发 |
| `issued` 读不了 | ``the store's catalog `issued`: …`` | 写 `YYYY-MM-DDTHH:MM:SSZ` |
| 比见过的旧 | `store catalog older than one already seen: its sequence is <n>, and <m> has been seen from this store …` / `…: it has no sequence, and <m> has been seen from this store` | `sequence` 只增不减；重新 `harnix-pack index` 也接着上一份加一 |
| 没有这个包 | `the store has no package `<id>`` | — |
| 没有这个版本 | `the store has no version <v> of `<id>` (it has …)` | — |
| `harnix_api` 不在范围 | `` `<id>` <v> is written for extension interface <n> and this Harnix implements <min> to <cur> `` | 见 §10.2 |
| 被撤或太旧 | `` `<id>` <v> is not installed from this store: the store revoked it: <理由> `` / `the store supports `<id>` from <min> on` | — |
| 没有适合的版本 | `the store has no version of `<id>` for extension interface <范围>` | — |
| 没有这个引擎的产物 | `` `<id>` <v> has no build for this Harnix's engine (`<指纹>`)… `` | 为客户端的引擎编，或用 `"*"` |
| 产物地址不对 | `the artifact's URL `<url>`: …` | `url` 是合法的相对或绝对 URL |
| sha256 不符 | `the package downloaded from <url> is not the one the store lists: its sha256 is <实际>, and the index says <目录里的>` | 目录里的 sha256 对着发出去的字节 |

下载下来的包之后的错（包里的签名、清单、能力、同意）属于安装流程，见扩展包 §9 与 §21。

## 10. 版本与兼容

### 10.1 目录格式 `format`

现在只有 `harnix-store-index@1`。格式的不兼容变化（改签名规则、改字段的意思、删必需字段）才升号（`@2`）；老客户端读到 `@2` 就拒，并说它读 `@1`。
所以商店一旦发 `@2`，老客户端就停了：过渡期应当**同时**在 `index.json`（`@1`）与新地址上各发一份。新地址与客户端怎么选属于将来的约定，客户端今天只读缺省地址或 profile 写的那一个。

### 10.2 `harnix_api` 的范围

一个版本的 `harnix_api` 是它的清单写的扩展包接口号。客户端认一个**范围** `[HARNIX_API_MIN, HARNIX_API]`（现在是 `3` 到 `3`，`harnix_pkg::manifest`）：

- 范围内的版本才会被选、被安装；范围外的版本在目录里照样列着，目录页把它标成装不了，点名装它答「written for extension interface n, and this Harnix implements …」；
- 不点名时，范围外的版本被跳过，「最新」是范围内最新的；一个包没有任何范围内的版本，答「no version … for extension interface …」；
- 商店应当对每个版本照实写 `harnix_api`，不要为了让老客户端装上而改它：客户端装的时候还会对包里清单的 `harnix_api` 再核一遍；
- 一份目录可以同时列新老接口的版本，每个客户端各取自己范围内的：商店不必为每个 Harnix 版本各发一份目录。

### 10.3 字段的增减

- **客户端忽略不认识的字段**（目录的任何一层，签名块除外，§4.1），但它们**照样被签名盖住**（§4.2）：商店可以加字段而不升 `format`，老客户端照常验、照常用，只是不看它们。
  删掉一个已签名的字段会让签名失败。
- 必需字段（§3）不能删。新字段对老客户端必须是可有可无的：客户端不会因为没见到它而改变放行的决定。
- 签名块、`SIGNATURES`（`harnix-ext-signatures@1`）是封闭的，加字段要升格式。

## 11. 规划：云服务要提供而客户端尚未用到的接口

这一节里的每一条都是**规划**（§11.4 的第一点与 §11.5 的前半已实现，在那里写明并指回正文）：客户端今天不调、不读，代码里没有对应类型，样例（`json planned`）只保证是合法 JSON。
路径、字段、错误码是建议，真正做的时候以实现为准并回写这份文档。认证、速率限制、审计日志都属于云服务自己的运维，不在这里展开。

通用约定（规划）：云服务的写接口在 `https://store.harnix.app/v1/` 下，JSON 进、JSON 出，发布者用令牌认证（`Authorization: Bearer …`，令牌与签名钥是两回事：令牌证明「谁在提交」，钥证明「谁做的包」）。
错误统一是下面这个信封，`code` 是机器读的，`message` 给人看：

```json planned
{"error": {"code": "key_unregistered", "message": "the publisher key 1a2b… is not registered for acme", "request_id": "r-8f3c"}}
```

### 11.1 发布者提交（规划）

对应 `harnix-pack publish`（尚未实现）。发布者把**已签名**的包（`harnix-pack sign` 的输出，`SIGNATURES` 里只有发布者的签名）交给商店，商店审核、编译各引擎的组件、副署、写进目录。

`POST /v1/submissions`，`Content-Type: application/octet-stream`，正文是 `.hxext`。同步答 `202`：

```json planned
{"submission": "sub_01hx", "package": "acme.notes", "version": "1.2.0", "status": "queued", "poll": "/v1/submissions/sub_01hx"}
```

商店在接收时就能查的先查、同步拒（`400`/`409`/`413`/`422`）：包能读、清单合法；`publisher` 与令牌对应；发布者签名对得上一把**已登记且有效**的钥（§11.3）；
`id` + `version` 没发布过（版本号一发布就不可改，要改就升版本，`version_exists`）；`harnix_api` 在商店当前接受的范围；大小不超过 256 MiB；包里没有发布者自己签的 `.cwasm`（商店只副署它自己编的）。

### 11.2 审核状态（规划）

`GET /v1/submissions/{id}` 答这次提交走到哪了；`status` 取下面几个值：

| `status` | 意思 |
|---|---|
| `queued` | 已收到，等审核 |
| `reviewing` | 在审：自动检查（签名、能力、静态扫描）与可能的人工审核 |
| `building` | 在为各引擎编译组件 |
| `published` | 已副署并进了目录，此后装得上；`index_expires` 是此时目录的有效期 |
| `rejected` | 被拒，`reasons` 是给发布者看的理由；同一个版本号不能重交，要升版本 |
| `withdrawn` | 发布者撤回（只有未发布时才行；已发布的走撤销，§11.6） |

```json planned
{"submission": "sub_01hx", "status": "rejected", "package": "acme.notes", "version": "1.2.0", "reasons": [{"code": "capability_unjustified", "message": "net: api.unknown.example is not explained in the README"}], "updated": "2026-12-02T08:00:00Z"}
```

另可提供 `GET /v1/packages/{id}/versions`（发布者看自己的版本与状态，含撤销），与目录分开：目录是给客户端读的，没有状态机。

### 11.3 发布者密钥的登记与轮换（规划）

今天商店对发布者的钥没有登记表：`harnix-pack countersign` 只查发布者签名自洽，信不信发布者靠商店人工。云服务应当有一张**发布者 → 钥**的登记表：

- `PUT /v1/publishers/{id}/keys/{key}` 登记一把新钥（要令牌；高风险动作应当再要一次带外确认）；`GET /v1/publishers/{id}/keys` 列出每把钥的 `status`（`active`、`retired`、`revoked`）与时间；
- **轮换**：先登记新钥（`active`），再用新钥签新版本；旧钥置 `retired`，**以它签过的已发布版本照常有效**，只是不能再签新版本；
- **泄露**：旧钥置 `revoked`，商店把它签过的**每个已发布版本**在下一份目录里打上 `revoked`（理由写钥泄露），并重新签目录（§6）。客户端装着的，会在设置里标出；
- 受信发布者（profile 的 `trusted_publishers` 与用户信任表）按**钥**记：轮换后，只信旧钥的用户在新版本上拿不到「受信」档，要加新钥；经商店副署的包仍是 `store` 等级，不受影响。

```json planned
{"publisher": "acme", "keys": [
  {"key": "9f1c…e2", "status": "active", "added": "2026-11-01T00:00:00Z"},
  {"key": "03aa…7d", "status": "retired", "added": "2025-06-01T00:00:00Z", "retired": "2026-11-01T00:00:00Z"}
]}
```

### 11.4 商店密钥的轮换与吊销（第一点已实现，其余规划）

今天的情形：商店钥是 Harnix 里内置的一张表（§4.4）；目录可以由几把钥各签一份，所以换钥可以有过渡期，但钥泄露仍只能发新版 Harnix。云服务与客户端还要一起做：

- **目录带多个签名**（已实现）：根上的 `signatures: [{key, signature}, …]`，新旧两把钥各签同一份目录，客户端有一把验得过就信；`signature` 照写给只读它的客户端。格式与签的字节见 §4.1，换钥的步骤见 §4.4，`harnix-pack sign-index` 给几次 `--key` 就用几把钥签（§12）；
- **吊销一把商店钥**：客户端内置的表里每把钥带 `not_after`，并能收到「某把钥自某时起不再信」的指示（`revoked_keys`，在签得过的目录里）。吊销只对已经读到这条指示的客户端有效，所以要与「钥被盗，必须发新版 Harnix」并存；
- **离线根钥**：内置的是一把离线保管的根钥，它只签「当前有效的商店签名钥表」（`keys.json`，带起止时间），日常的目录签名由表里的钥做。根钥自己的更换只能靠新版 Harnix；
- 包里的副署用的是同一张表（§4.4）：表里去掉一把钥，用它副署的包在下次启动时的验证就不再是 `store` 等级。

```json planned
{"format": "harnix-store-keys@1", "keys": [
  {"key": "c7a9…05", "not_before": "2026-01-01T00:00:00Z", "not_after": "2027-01-01T00:00:00Z"},
  {"key": "5d10…b4", "not_before": "2026-12-01T00:00:00Z"}
], "revoked_keys": [{"key": "aa01…9e", "since": "2026-10-01T00:00:00Z", "reason": "compromised"}], "expires": "2027-01-01T00:00:00Z"}
```

### 11.5 目录的新鲜度（防回滚已实现，条件请求规划）

`issued`、单调递增的 `sequence` 与客户端的防回滚已实现，见 §3.2、§5、§8.1。仍是规划的：条件请求（`ETag` / `If-None-Match`），让客户端少拉没变的目录。

### 11.6 撤销的接口（规划）

今天撤销是商店的人改目录再 `harnix-pack sign-index`（`revoked`、`min_version`，§6）。云服务应当提供 `POST /v1/packages/{id}/versions/{version}/revoke {"reason": "…"}`
与对应的取消，并在**几分钟内**发出新签的目录；对「钥泄露」这种批量撤销，一条 `POST /v1/publishers/{id}/keys/{key}/revoke` 撤掉它签过的所有版本（§11.3）。

### 11.7 错误码（规划）

| `code` | HTTP | 意思 |
|---|---|---|
| `unauthorized` | 401 | 没有令牌或令牌无效 |
| `forbidden` | 403 | 令牌不属于这个发布者 |
| `package_invalid` | 422 | 包读不了、清单不合法、`publisher` 与令牌不符 |
| `signature_invalid` | 422 | 发布者签名对不上，或没有覆盖应覆盖的文件 |
| `key_unregistered` | 422 | 签名的钥不在这位发布者的登记表里 |
| `key_revoked` | 422 | 签名的钥已吊销 |
| `version_exists` | 409 | 这个 `id` + `version` 已提交过，版本号不可重用 |
| `harnix_api_unsupported` | 422 | `harnix_api` 不在商店当前接受的范围 |
| `too_large` | 413 | 超过 256 MiB |
| `rate_limited` | 429 | 太频繁，`Retry-After` 给等多久 |
| `review_rejected` | 200（在提交状态里） | 审核没通过，理由在 `reasons` |

## 12. 商店一侧的现行操作（已实现）

商店今天靠 `harnix-pack`（扩展包 §10）发布，没有服务端程序：

1. 发布者 `harnix-pack sign` 后把包交给商店（带外）；
2. 商店 `harnix-pack countersign <包> --key <商店钥> [--artifact <x.cwasm>]…`：查发布者签名，加自己为各引擎编出的组件，副署；
3. 把副署过的 `.hxext` 放进商店目录的 `packages/`；`harnix-pack index <商店目录> --key <商店钥> [--name <名字>] [--days <天数>] [--sequence <n>]` 写出并签好 `index.json`
   （每个包按它有组件的每个引擎各列一个产物，地址是相对的；缺省 14 天后过期；`issued` 是此刻，`sequence` 接着已有的 `index.json` 加一，没有就是 1）；
4. 撤一个版本、提高 `min_version`：直接改 `index.json`，再 `harnix-pack sign-index <index.json> --key <商店钥> [--days <天数> | --expires <时间>] [--sequence <n>]` 重签（`sequence` 缺省加一）；
   换钥的过渡期给两次 `--key`，旧钥在前（§4.4）；
5. 没改动也要在过期前重复第 4 步（§5）；
6. 把目录与 `packages/` 放到 `https://store.harnix.app/` 下。

包里的 `SIGNATURES`（发布者签、商店副署）的格式在扩展包 §8；形状如下，样例里的值是占位，只核对结构：

```json signatures-file
{
  "format": "harnix-ext-signatures@1",
  "files": {
    "harnix-ext.toml": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
    "ui/card.js": "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
    "wasm/tools.wasm": "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
    "wasm/tools.wasmtime-50.0.3+aarch64-apple-darwin+bcbed0091835.cwasm": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
  },
  "publisher": {
    "id": "acme",
    "key": "1111111111111111111111111111111111111111111111111111111111111111",
    "files": [
      "harnix-ext.toml",
      "ui/card.js",
      "wasm/tools.wasm"
    ],
    "signature": "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"
  },
  "store": {
    "key": "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c",
    "signature": "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"
  }
}
```
