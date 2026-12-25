<img src="docs/icon.png" width="128" alt="">

# Data Quick Look

Finder'da bir SQLite, Parquet veya HDF5 dosyası seçin, boşluk tuşuna basın ve
içindeki tablolara bakın. Ücretsiz ve açık kaynaktır.

![Uydurma bir SQLite veritabanının "parts" tablosu, yanında diğer tabloların listesi](docs/preview.png)

[English](README.md)

## Kurulum

Intel işlemcide macOS 10.15 veya sonrası, Apple silicon'da macOS 11 veya sonrası
gerekir. Tek uygulama ikisinde de çalışır.

### Homebrew ile

```bash
brew install --cask furkansariboga/tap/data-quick-look
```

```bash
open "/Applications/Data Quick Look.app"
```

Uygulamayı kurduktan sonra bir kez açın. **Her `brew upgrade` sonrasında da bir kez
açın.** macOS, Quick Look eklentisini böyle bulur. Homebrew macOS 10.15'te çalışmaz,
orada zip dosyasını kullanın.

Uygulama Apple tarafından onaylanmış (notarized) değildir.
[Cask](https://github.com/furkansariboga/homebrew-tap), indirme sırasında konan
karantina işaretini bu uygulamadan kaldırır, bu yüzden Gatekeeper onu denetlemez.
Bunu istemiyorsanız zip dosyasını kullanın.

- Güncelleme: `brew upgrade --cask data-quick-look`, sonra uygulamayı bir kez açın.
- Kaldırma: `brew uninstall --cask data-quick-look`

### Zip ile

1. [Sürümler](../../releases) sayfasından `DataQuickLook-….zip` dosyasını indirip açın.
2. **Data Quick Look** uygulamasını Uygulamalar klasörüne taşıyın.
3. Uygulamayı açın. Ücretli bir Apple hesabı gerektiği için uygulama onaylı
   (notarized) değildir. macOS açmayı reddederse Sistem Ayarları > Gizlilik ve
   Güvenlik bölümünde **Yine de Aç** seçeneğini kullanın ya da Terminal'de şunu
   çalıştırın:

   ```bash
   xattr -dr com.apple.quarantine "/Applications/Data Quick Look.app"
   ```

### Uygulamayı bir kez açın

macOS eklentiyi, uygulama ilk kez ve her güncellemeden sonra açıldığında bulur.
Ardından Finder'da bir dosya seçip boşluk tuşuna basın. Uygulama, eklentinin etkin
olup olmadığını da gösterir.

## Dosyalar

| Biçim | Uzantılar |
| --- | --- |
| SQLite 3 | `.sqlite` `.sqlite3` `.sqlitedb` `.db` `.db3` `.s3db` `.sl3` `.gpkg` `.mbtiles` |
| Parquet | `.parquet` `.pq` `.parq` |
| HDF5 | `.h5` `.hdf5` `.he5` `.h5ad` `.nc4` `.hdf` |

Uzantı değil, içerik belirleyicidir. Bir `.db` veya `.hdf` dosyası başka bir
biçimdeyse önizleme bunu söyler.

## Ne gösterir

- **SQLite:** tablolar ve görünümler (view), sütunların türleri ve anahtarları, satırlar.
- **Parquet:** satırlar, sütunların türü, sıkıştırması ve kodlaması, satır grupları.
- **HDF5:** grup ve veri kümesi ağacı; boyutlar, türler, filtreler, öznitelikler ve
  değerler. Üç veya daha çok boyutlu veri kümelerinden bir dilim gösterir.
- Sayılar sağa hizalıdır, `NULL` gridir, ikili veriler boyutuyla görünür.
- Verinin yalnızca bir bölümünü görüyorsanız sarı bir şerit bunu söyler.
- Finder'da ilk tablonun küçük bir resmi görünür. `.sqlite`, `.sqlite3` ve `.db`
  dosyalarında görünmez, çünkü macOS uygulamaların bunlar için resim üretmesine izin
  vermez.

Uygulamanın arayüzü İngilizcedir.

![Uydurma bir HDF5 dosyasındaki veri kümesi ve grup ağacı](docs/preview-hdf5.png)

## Sınırlar

- Önizleme bir tablonun ilk 1.000 satırını ve 200 sütununu gösterir. Arama, sıralama
  ve dışa aktarma yoktur.
- Uzun metinler 300 karakterden sonra kesilir.
- Bir tabloyu okumak 5 saniyeyi geçerse durdurulur. Yavaş bir SQLite görünümünde
  bu olabilir.
- SQLite veritabanının yanındaki `-wal` dosyasında, veritabanına henüz işlenmemiş
  değişiklikler bulunur. Önizleme bu dosyayı okumaz ama size bildirir.
- Şifreli dosyalar gösterilemez.
- Parquet: listelerinde milyonlarca öğe olan bir sütun gösterilemez. Önizleme bunu
  bildirir.
- HDF5: başka dosyalara giden bağlantılar, dış veriler ve sanal veri kümeleri
  izlenmez. LZF, LZ4 ve Zstandard dışındaki eklenti sıkıştırmaları (örneğin Blosc)
  desteklenmez. Szip denenmedi. Ağaç 3.000 öğede ve 32 düzeyde durur.
- HDF4 ve klasik NetCDF dosyaları farklı biçimlerdir, gösterilemez.

## Önizleme görünmezse

- Uygulamayı açın. Eklentinin etkin olup olmadığını söyler.
- Aynı dosyaları başka bir uygulama da gösterebilir. macOS bunlardan yalnızca birini
  kullanır. Diğerini Sistem Ayarları'ndaki Quick Look eklentilerinden kapatın.
- Başka bir uygulama dosyalarınıza kendi türünü verebilir. macOS'in kullandığı türü
  görmek için:

  ```bash
  mdls -name kMDItemContentType tablo.parquet
  ```

  Data Quick Look bu türü tanımıyorsa lütfen türü yazarak bir issue açın.
- Quick Look'u yeniden başlatın:

  ```bash
  qlmanage -r
  ```

## Gizlilik ve güvenlik

Uygulama dosyalarınızı hiç değiştirmez ve ağı kullanmaz. Eklentiler macOS'in korumalı
alanında (sandbox) çalışır ve yalnızca gösterilen dosyayı okuyabilir. SQLite
veritabanı salt okunur ve değişmez olarak açılır, bu yüzden yanında yeni dosya oluşmaz.

## Derleme

Adımlar [İngilizce README](README.md#build) içindedir.

## İletişim

[Issues](../../issues) sayfası veya furkansaribogaci@gmail.com

## Lisans

[MIT](LICENSE). Uygulamada SQLite (kamu malı), Zstandard (BSD) ve özgür lisanslı Rust
kütüphaneleri vardır. Metinleri [third_party/NOTICES.md](third_party/NOTICES.md)
dosyasında ve uygulamanın içindedir.

Bu uygulama bağımsız bir projedir. SQLite, Apache Parquet ve HDF5'in arkasındaki
projelerle ve şirketlerle bağlantısı yoktur, onlar tarafından desteklenmez. Adları
yalnızca hangi dosyaların açıldığını belirtir.
