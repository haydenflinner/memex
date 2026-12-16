use anyhow::{bail, ensure, Context, Result};
use arrow_array::RecordBatch;
use arrow_select::concat::concat_batches;
use futures::TryStreamExt;
use iceberg::{
    arrow::{
        arrow_schema_to_schema_auto_assign_ids, schema_to_arrow_schema, strip_metadata_from_schema,
    },
    spec::{DataContentType, DataFileBuilder, DataFileFormat, Struct},
    transaction::{ApplyTransactionAction, Transaction},
    Catalog, CatalogBuilder, NamespaceIdent, TableCreation, TableIdent,
};
use iceberg_catalog_rest::{RestCatalog, RestCatalogBuilder};
use iceberg_storage_opendal::OpenDalStorageFactory;
use literate_streamtab::circuit::{add, integrate, ZSet};
use memex_seaweed::{Archive, Format};
use object_store::aws::AmazonS3Builder;
use parquet::arrow::{arrow_reader::ParquetRecordBatchReaderBuilder, ArrowWriter};
use std::{env, fs, path::Path, sync::Arc};

fn endpoint() -> Result<String> {
    env::var("AWS_ENDPOINT_URL").context("set AWS_ENDPOINT_URL")
}

fn archive(root: &Path, format: Format) -> Result<Archive> {
    let url = endpoint()?;
    let store = AmazonS3Builder::from_env()
        .with_bucket_name(env::var("MEMEX_BUCKET")?)
        .with_allow_http(url.starts_with("http://"))
        .with_endpoint(url)
        .build()?;
    Ok(Archive::new(
        Arc::new(store),
        root,
        &env::var("MEMEX_SCOPE")?,
        format,
    )?)
}

// r[impl venti.iceberg]
async fn catalog() -> Result<RestCatalog> {
    let mut props = std::collections::HashMap::from([
        ("uri".into(), env::var("MEMEX_CATALOG")?),
        ("warehouse".into(), env::var("MEMEX_WAREHOUSE")?),
        ("s3.endpoint".into(), endpoint()?),
        (
            "s3.region".into(),
            env::var("AWS_REGION").unwrap_or_else(|_| "us-east-1".into()),
        ),
        ("s3.path-style-access".into(), "true".into()),
    ]);
    for (prop, var) in [
        ("s3.access-key-id", "AWS_ACCESS_KEY_ID"),
        ("s3.secret-access-key", "AWS_SECRET_ACCESS_KEY"),
        ("s3.session-token", "AWS_SESSION_TOKEN"),
        ("token", "MEMEX_CATALOG_TOKEN"),
    ] {
        if let Ok(value) = env::var(var) {
            props.insert(prop.into(), value);
        }
    }
    Ok(RestCatalogBuilder::default()
        .with_storage_factory(Arc::new(OpenDalStorageFactory::S3 {
            customized_credential_load: None,
        }))
        .load("seaweed", props)
        .await?)
}

fn parquet(path: &str) -> Result<RecordBatch> {
    let reader = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(path)?)?;
    let schema = reader.schema().clone();
    let batches = reader.build()?.collect::<Result<Vec<_>, _>>()?;
    Ok(concat_batches(&schema, &batches)?)
}

fn encode(batch: &RecordBatch) -> Result<Vec<u8>> {
    let mut writer = ArrowWriter::try_new(Vec::new(), batch.schema(), None)?;
    writer.write(batch)?;
    Ok(writer.into_inner()?)
}

async fn read(cat: &RestCatalog, id: &TableIdent) -> Result<RecordBatch> {
    let table = cat.load_table(id).await?;
    eprintln!(
        "metadata={} snapshot={:?}",
        table.metadata_location_result()?,
        table.metadata().current_snapshot_id()
    );
    let schema = schema_to_arrow_schema(table.metadata().current_schema())?;
    let batches: Vec<RecordBatch> = table
        .scan()
        .build()?
        .to_arrow()
        .await?
        .try_collect()
        .await?;
    Ok(concat_batches(&Arc::new(schema), &batches)?)
}

// r[impl env.analytics]
// Each incoming Arrow batch contributes one weighted key. Keep the
// namespace in that key even when two tenants use the same table name.
#[derive(Default)]
struct Counts(ZSet<(String, String)>);

impl Counts {
    fn tick(&mut self, tenant: &str, table: &str, rows: i64) -> i64 {
        let key = (tenant.to_owned(), table.to_owned());
        let mut delta = ZSet::new();
        add(&mut delta, key.clone(), rows);
        integrate(&mut self.0, &delta);
        self.0.get(&key).copied().unwrap_or_default()
    }
}

async fn count(cat: &RestCatalog, tenant: &str, name: &str) -> Result<i64> {
    let table = cat
        .load_table(&TableIdent::new(
            NamespaceIdent::new(tenant.into()),
            name.into(),
        ))
        .await?;
    let mut batches = table.scan().build()?.to_arrow().await?;
    let mut view = Counts::default();
    let mut total = 0;
    while let Some(batch) = batches.try_next().await? {
        total = view.tick(tenant, name, batch.num_rows().try_into()?);
    }
    Ok(total)
}

// A bounded, single-file import into a new unpartitioned v2 table.
async fn publish(cat: &RestCatalog, id: &TableIdent, input: RecordBatch) -> Result<()> {
    let schema = arrow_schema_to_schema_auto_assign_ids(&input.schema())?;
    let fields = schema_to_arrow_schema(&schema)?;
    ensure!(
        strip_metadata_from_schema(&fields)? == strip_metadata_from_schema(&input.schema())?,
        "schema cannot round-trip through Iceberg"
    );
    let batch = RecordBatch::try_new(Arc::new(fields), input.columns().to_vec())?;
    let data = encode(&batch)?;
    let table = cat
        .create_table(
            &id.namespace,
            TableCreation::builder()
                .name(id.name.clone())
                .schema(schema)
                .build(),
        )
        .await?;
    let path = format!(
        "{}/data/{}.parquet",
        table.metadata().location().trim_end_matches('/'),
        blake3::hash(&data)
    );
    let file = DataFileBuilder::default()
        .content(DataContentType::Data)
        .file_path(path.clone())
        .file_format(DataFileFormat::Parquet)
        .file_size_in_bytes(data.len() as u64)
        .record_count(batch.num_rows() as u64)
        .partition(Struct::empty())
        .partition_spec_id(table.metadata().default_partition_spec_id())
        .build()?;
    table.file_io().new_output(path)?.write(data.into()).await?;
    let tx = Transaction::new(&table);
    tx.fast_append()
        .add_data_files([file])
        .apply(tx)?
        .commit(cat)
        .await?;
    let output = read(cat, id).await?;
    ensure!(batch == output, "stored schema or rows differ from input");
    println!("verified {} rows", output.num_rows());
    Ok(())
}

fn crypto() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

#[tokio::main]
async fn main() -> Result<()> {
    crypto();
    let args: Vec<String> = env::args().skip(1).collect();
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let ns = |s: &str| NamespaceIdent::new(s.into());
    let id = |s: &str, t: &str| TableIdent::new(ns(s), t.into());
    match args.as_slice() {
        [kind @ ("blob" | "venti"), op, cache, rest @ ..] => {
            let format = if *kind == "blob" {
                Format::Blob
            } else {
                Format::Venti
            };
            let store = archive(Path::new(cache), format)?;
            match (*op, rest) {
                ("put", [path]) => println!("{}", store.put(&fs::read(path)?).await?),
                ("get", [hash, path]) => fs::write(path, store.get(hash).await?)?,
                _ => bail!("use put CACHE FILE or get CACHE HASH OUTPUT"),
            }
        }
        ["namespace", name] => {
            catalog()
                .await?
                .create_namespace(&ns(name), Default::default())
                .await?;
        }
        ["namespaces"] => {
            for n in catalog().await?.list_namespaces(None).await? {
                println!("{n}");
            }
        }
        ["tables", name] => {
            for t in catalog().await?.list_tables(&ns(name)).await? {
                println!("{t}");
            }
        }
        ["register", n, t, metadata] => {
            catalog()
                .await?
                .register_table(&id(n, t), metadata.to_string())
                .await?;
        }
        ["publish", n, t, path] => publish(&catalog().await?, &id(n, t), parquet(path)?).await?,
        ["count", n, t] => println!("{}", count(&catalog().await?, n, t).await?),
        ["read", n, t, path] => {
            let batch = read(&catalog().await?, &id(n, t)).await?;
            fs::write(path, encode(&batch)?)?;
        }
        _ => bail!(
            "use blob|venti put|get, namespace NAME, namespaces, tables NAME, \
             register NS TABLE METADATA_URI, count NS TABLE, publish|read NS TABLE PARQUET"
        ),
    }
    Ok(())
}

#[cfg(test)]
mod live {
    use super::*;
    use arrow_array::{ArrayRef, BooleanArray, Int64Array, StringArray};
    use object_store::ObjectStoreExt;

    // r[verify env.analytics]
    #[test]
    fn separate_integrals() {
        let mut view = Counts::default();
        assert_eq!(view.tick("east", "orders", 3), 3);
        assert_eq!(view.tick("west", "orders", 7), 7);
        assert_eq!(view.tick("east", "orders", -2), 1);
        assert_eq!(view.tick("east", "stock", 2), 2);
        assert_eq!(view.tick("west", "orders", 0), 7);
    }

    // r[verify venti.s3] r[verify venti.remote-integrity]
    #[tokio::test]
    #[ignore = "overwrites an object in a disposable SeaweedFS bucket"]
    async fn live_tree() -> Result<()> {
        crypto();
        let tmp = tempfile::tempdir()?;
        let warm = archive(tmp.path(), Format::Venti)?;
        let card = b"venti-block/1\nkind:4:text\ntext:4:pear\n";
        let leaf = warm.put(card).await?;
        ensure!(warm.put(card).await? == leaf);
        let manifest = format!("venti-tree/1\ncount:2\n{leaf}\n{leaf}\n");
        let root = warm.put(manifest.as_bytes()).await?;
        let cold = archive(&tmp.path().join("cold"), Format::Venti)?;
        let tree = String::from_utf8(cold.get(&root).await?)?;
        ensure!(tree == manifest);
        for hash in tree.lines().skip(2) {
            ensure!(cold.get(hash).await? == card);
        }
        let url = endpoint()?;
        ensure!(url.starts_with("http://127.0.0.1:") && env::var("MEMEX_BUCKET")? == "memex-test");
        let s3 = AmazonS3Builder::from_env()
            .with_bucket_name("memex-test")
            .with_allow_http(true)
            .with_endpoint(url)
            .build()?;
        let key = format!("{}/sha256/{leaf}", env::var("MEMEX_SCOPE")?);
        s3.put(&key.as_str().into(), "short".into()).await?;
        let empty = tmp.path().join("empty");
        let fresh = archive(&empty, Format::Venti)?;
        let error = fresh.get(&leaf).await.unwrap_err();
        eprintln!("tree={root} {error}");
        ensure!(matches!(error, memex_seaweed::Error::Integrity { .. }));
        ensure!(!empty.join(key).exists());
        Ok(())
    }

    // r[verify venti.iceberg]
    #[tokio::test]
    #[ignore = "creates a namespace and table in an empty SeaweedFS table bucket"]
    async fn live_iceberg() -> Result<()> {
        crypto();
        let cat = catalog().await?;
        let ns = NamespaceIdent::new("orchard".into());
        let id = TableIdent::new(ns.clone(), "harvest".into());
        cat.create_namespace(&ns, Default::default()).await?;
        ensure!(cat.list_namespaces(None).await?.contains(&ns));
        let batch = RecordBatch::try_from_iter([
            (
                "count",
                Arc::new(Int64Array::from(vec![1, -7, 9007199254740993])) as ArrayRef,
            ),
            (
                "fruit",
                Arc::new(StringArray::from(vec![Some("梨"), None, Some("plum")])) as ArrayRef,
            ),
            (
                "ripe",
                Arc::new(BooleanArray::from(vec![true, false, true])) as ArrayRef,
            ),
        ])?;
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("harvest.parquet");
        fs::write(&file, encode(&batch)?)?;
        publish(&cat, &id, parquet(file.to_str().unwrap())?).await?;
        let fresh = catalog().await?;
        ensure!(fresh.list_tables(&ns).await?.contains(&id));
        let out = read(&fresh, &id).await?;
        ensure!(count(&fresh, "orchard", "harvest").await? == 3);
        ensure!(strip_metadata_from_schema(&out.schema())? == *batch.schema());
        ensure!(out.columns() == batch.columns());
        Ok(())
    }
}
