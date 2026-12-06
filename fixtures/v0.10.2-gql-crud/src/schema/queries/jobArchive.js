const {Job} = require('../types/Job');
const {queryMixin} = require('../../helpers/crudSchemaMixins');

// A second root namespace on the same model.
module.exports = {
  ...queryMixin({
    commonResolve(parent, args, context) {
      return context;
    },
    type: Job,
    customTypeName: 'jobArchive',
  }),
};
