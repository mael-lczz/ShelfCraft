PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE volumes(uuid TEXT PRIMARY KEY, name TEXT NOT NULL);
INSERT INTO volumes VALUES('A','A');
CREATE TABLE sources(id INTEGER PRIMARY KEY, volume TEXT NOT NULL, path TEXT NOT NULL, active INTEGER NOT NULL);
INSERT INTO sources VALUES(1,'A','Photos',1);
INSERT INTO sources VALUES(2,'A','Import',1);
CREATE TABLE folders(id INTEGER PRIMARY KEY, volume TEXT NOT NULL, path TEXT NOT NULL, UNIQUE(volume, path));
INSERT INTO folders VALUES(1,'A','Photos');
INSERT INTO folders VALUES(2,'A','Photos/Été');
INSERT INTO folders VALUES(3,'A','Import');
INSERT INTO folders VALUES(4,'A','Import/2025');
INSERT INTO folders VALUES(5,'A','Photos/Rangé');
CREATE TABLE photos(
  id INTEGER PRIMARY KEY, folder INTEGER NOT NULL, name TEXT NOT NULL, kind TEXT NOT NULL,
  size INTEGER NOT NULL, mtime INTEGER NOT NULL, added INTEGER NOT NULL, print INTEGER NOT NULL,
  ready INTEGER NOT NULL, missing INTEGER NOT NULL, error TEXT,
  taken INTEGER, camera TEXT, lens TEXT, focal REAL, aperture REAL, shutter REAL, iso INTEGER, ev REAL, lat REAL, lon REAL,
  width INTEGER NOT NULL, height INTEGER NOT NULL, orientation INTEGER NOT NULL, pw INTEGER NOT NULL, ph INTEGER NOT NULL,
  marks TEXT NOT NULL, unsaved INTEGER NOT NULL, xmp_error TEXT,
  xmp_print INTEGER NOT NULL, xmp_mtime INTEGER NOT NULL, xmp_marks TEXT NOT NULL
);
INSERT INTO photos VALUES(1,1,'IMG_2.jpg','jpeg',26805,1798028871610819973,1798028871,-4990342644046745137,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,6,640,480,'{"rating":0,"flag":"pick","label":"green","orientation":null,"keywords":["Lieu|Besançon","voyage"]}',0,NULL,-2591358381508752259,1798028872440153042,'{"rating":0,"flag":"pick","label":"green","orientation":null,"keywords":["Lieu|Besançon","voyage"]}');
INSERT INTO photos VALUES(2,1,'IMG_3.jpg','jpeg',26340,1798028871613422483,1798028871,885542524726652694,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":0,"flag":"reject","label":null,"orientation":null,"keywords":[]}',0,NULL,-5419703886421657967,1798028872447891198,'{"rating":0,"flag":"reject","label":null,"orientation":null,"keywords":[]}');
INSERT INTO photos VALUES(3,1,'IMG_4.jpg','jpeg',24709,1798028871616014952,1798028871,3236424664447052848,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":0,"flag":"none","label":null,"orientation":6,"keywords":[]}',0,NULL,-2834550518799167502,1798028872450960127,'{"rating":0,"flag":"none","label":null,"orientation":6,"keywords":[]}');
INSERT INTO photos VALUES(4,1,'IMG_5.jpg','jpeg',26968,1798028871618632796,1798028871,-8840663745380411060,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":2,"flag":"none","label":null,"orientation":null,"keywords":[]}',0,NULL,-870885023440941598,1798028874951567261,'{"rating":2,"flag":"none","label":null,"orientation":null,"keywords":[]}');
INSERT INTO photos VALUES(5,5,'IMG_1.jpg','jpeg',26392,1798028871608124921,1798028871,1798934288516767332,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":5,"flag":"pick","label":null,"orientation":null,"keywords":["Lieu|Besançon","voyage"]}',0,NULL,7916993615087274619,1798028872444428768,'{"rating":5,"flag":"pick","label":null,"orientation":null,"keywords":["Lieu|Besançon","voyage"]}');
INSERT INTO photos VALUES(6,4,'IMG_0001-2.JPG','jpeg',24707,1765760400000000000,1798028873,-2534080569993581417,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":0,"flag":"none","label":null,"orientation":null,"keywords":["Lieu|Mer"]}',0,NULL,-290039508224397594,1798028874120290350,'{"rating":0,"flag":"none","label":null,"orientation":null,"keywords":["Lieu|Mer"]}');
INSERT INTO photos VALUES(7,4,'IMG_0001.CR3','cr3',20,1765587600000000000,1798028873,6921693964340436486,1,0,'Fichier abîmé ou format inconnu.',NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,0,0,1,0,0,'{"rating":5,"flag":"none","label":null,"orientation":null,"keywords":["Lieu|Mer"]}',0,NULL,-7134446535908691245,1798028874001859418,'{"rating":5,"flag":"none","label":null,"orientation":null,"keywords":["Lieu|Mer"]}');
INSERT INTO photos VALUES(8,4,'IMG_0001.JPG','jpeg',24709,1765587600000000000,1798028873,8343900912831508288,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":2,"flag":"none","label":null,"orientation":null,"keywords":["Lieu|Mer"]}',0,NULL,4391679934564892412,1798028874115543248,'{"rating":2,"flag":"none","label":null,"orientation":null,"keywords":["Lieu|Mer"]}');
INSERT INTO photos VALUES(9,4,'IMG_0002.JPG','jpeg',24709,1765674000000000000,1798028873,5326740745985498625,1,0,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,640,480,1,640,480,'{"rating":0,"flag":"none","label":null,"orientation":null,"keywords":["Lieu|Mer"]}',0,NULL,-290039508224397594,1798028874110429269,'{"rating":0,"flag":"none","label":null,"orientation":null,"keywords":["Lieu|Mer"]}');
CREATE TABLE imports(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, volume TEXT NOT NULL, dest TEXT NOT NULL, mode TEXT NOT NULL,
  photos INTEGER NOT NULL, errors INTEGER NOT NULL, agent INTEGER NOT NULL);
INSERT INTO imports VALUES(1,1798028873,'CARTE','/essai/disque/Import','copy',4,0,0);
CREATE TABLE import_files(import INTEGER NOT NULL, photo INTEGER, print INTEGER NOT NULL);
INSERT INTO import_files VALUES(1,7,6921693964340436486);
INSERT INTO import_files VALUES(1,8,8343900912831508288);
INSERT INTO import_files VALUES(1,9,5326740745985498625);
INSERT INTO import_files VALUES(1,6,-2534080569993581417);
CREATE TABLE collections(id INTEGER PRIMARY KEY, parent INTEGER, name TEXT NOT NULL, content TEXT NOT NULL);
INSERT INTO collections VALUES(1,NULL,'Voyages','"set"');
INSERT INTO collections VALUES(2,1,'Rome','"album"');
INSERT INTO collections VALUES(3,1,'Meilleures','{"smart":{"filter":{"rating":[">=",4],"flags":[],"labels":[],"kinds":[],"camera":null,"lens":null,"from":null,"to":null,"keyword":null,"text":"","query":""},"folder":null}}');
CREATE TABLE collection_photos(collection INTEGER NOT NULL, photo INTEGER NOT NULL, PRIMARY KEY(collection, photo)) WITHOUT ROWID;
INSERT INTO collection_photos VALUES(0,1);
INSERT INTO collection_photos VALUES(2,1);
INSERT INTO collection_photos VALUES(2,2);
INSERT INTO collection_photos VALUES(2,5);
CREATE TABLE stacks(id INTEGER PRIMARY KEY, open INTEGER NOT NULL);
INSERT INTO stacks VALUES(1,0);
CREATE TABLE stack_photos(photo INTEGER PRIMARY KEY, stack INTEGER NOT NULL, place INTEGER NOT NULL);
INSERT INTO stack_photos VALUES(3,1,0);
INSERT INTO stack_photos VALUES(4,1,1);
CREATE TABLE operations(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, name TEXT NOT NULL, agent INTEGER NOT NULL, state INTEGER NOT NULL,
  undoes INTEGER, photos INTEGER NOT NULL, done INTEGER NOT NULL, extra TEXT NOT NULL);
INSERT INTO operations VALUES(1,1798028874,'Cinq étoiles',0,1,NULL,1,1,'{"kind":"sort","marks":[],"members":[],"albums":[],"folders":[["A","Photos/Rangé"]]}');
INSERT INTO operations VALUES(2,1798028874,'Pivoter à droite',0,1,NULL,1,1,'{"kind":"rotate","marks":[],"members":[],"albums":[],"folders":[]}');
CREATE TABLE operation_files(op INTEGER NOT NULL, n INTEGER NOT NULL, grp INTEGER NOT NULL, photo INTEGER, copy INTEGER NOT NULL,
  from_volume TEXT NOT NULL, from_path TEXT NOT NULL, to_volume TEXT NOT NULL, to_path TEXT NOT NULL,
  size INTEGER NOT NULL, done INTEGER NOT NULL, PRIMARY KEY(op, n)) WITHOUT ROWID;
INSERT INTO operation_files VALUES(1,1,1,5,0,'A','Photos/Été/IMG_1.jpg','A','Photos/Rangé/IMG_1.jpg',26392,1);
INSERT INTO operation_files VALUES(1,2,1,NULL,0,'A','Photos/Été/IMG_1.xmp','A','Photos/Rangé/IMG_1.xmp',927,1);
CREATE TABLE rewrites(op INTEGER NOT NULL, n INTEGER NOT NULL, photo INTEGER NOT NULL, volume TEXT NOT NULL, path TEXT NOT NULL,
  before TEXT NOT NULL, after TEXT NOT NULL, mtime INTEGER NOT NULL, back BLOB NOT NULL, turn_from INTEGER, turn_to INTEGER,
  done INTEGER NOT NULL, PRIMARY KEY(op, n)) WITHOUT ROWID;
INSERT INTO rewrites VALUES(2,1,1,'A','Photos/IMG_2.jpg','3c3e50dfec230bca09de63db4d1878a1f6f005f544c6eadb25cb24200828d7d1','cf3f7895429427d8194ac2ce0064fcfef3afe02d0296f05ad7fa0c39443e97fc',1798028871610819973,x'140000000000000024000000000000000000000000000000',1,6,1);
CREATE TABLE looks(photo INTEGER PRIMARY KEY, print INTEGER NOT NULL, turn INTEGER NOT NULL, full BLOB, look BLOB);
CREATE TABLE agent_acts(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, agent TEXT NOT NULL, session TEXT NOT NULL, tool TEXT NOT NULL,
  label TEXT NOT NULL, photos TEXT NOT NULL, count INTEGER NOT NULL, state TEXT NOT NULL, error TEXT, op INTEGER);
INSERT INTO agent_acts VALUES(1,1798028874,'Essai','s1','mark_photos','2 étoiles','[4]',1,'done',NULL,NULL);
CREATE INDEX photos_folder ON photos(folder);
CREATE INDEX import_files_photo ON import_files(photo);
CREATE INDEX collection_photos_photo ON collection_photos(photo);
COMMIT;
PRAGMA user_version=6;
