-- Versioned technical bootstrap for the initial product.
-- Empty markets, domains, surfaces, and capabilities do not authorize a launch.
BEGIN;

INSERT INTO platform_product_catalog.products (
    id,
    product_key,
    display_name,
    brand_name,
    status
) VALUES (
    '01a28854-224f-73e6-9638-9c3ccd7a3ec8',
    'beauty-wellness',
    'Beauty & Wellness',
    'Beauty & Wellness',
    'draft'
);

INSERT INTO platform_product_catalog.product_configurations (
    product_id,
    version,
    schema_version,
    configuration,
    status,
    published_at
) VALUES (
    '01a28854-224f-73e6-9638-9c3ccd7a3ec8',
    1,
    'product-config.v1',
    '{"branding":{"displayName":"Beauty & Wellness","brandName":"Beauty & Wellness"},"domains":[],"markets":[],"surfaces":[],"capabilities":[]}'::jsonb,
    'published',
    clock_timestamp()
);

UPDATE platform_product_catalog.products
   SET status = 'active',
       published_configuration_version = 1,
       updated_at = clock_timestamp()
 WHERE id = '01a28854-224f-73e6-9638-9c3ccd7a3ec8';

COMMIT;
