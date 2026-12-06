const {mutationsMixin} = require('../../helpers/crudSchemaMixins');
const {LooseType} = require('../types/LooseType');

const namespace = process.env.MUTATION_NAMESPACE;

// `namespace` is not a string literal: no inner container, the leaves stay
// directly under the root.
module.exports = {
  ...mutationsMixin({
    namespace,
    type: LooseType,
  }),
};
