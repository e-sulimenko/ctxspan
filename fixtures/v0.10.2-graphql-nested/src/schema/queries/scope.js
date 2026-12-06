const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {MetadataAggregatorInstanceType} = require('../types/MetadataAggregatorInstanceType');

// `scope` is the root; the type name becomes an inner container.
module.exports = {
  ...queryMixin({
    scope: 'mda',
    type: MetadataAggregatorInstanceType,
  }),
};
