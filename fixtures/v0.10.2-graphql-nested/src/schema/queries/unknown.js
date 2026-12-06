const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {SegmentType} = require('../types/SegmentType');

const SOME_PICKS = process.env.PICKS || [];

// The pick set is not a literal: no generated children, extensions only.
module.exports = {
  ...queryMixin({
    type: SegmentType,
    pickedQueries: SOME_PICKS,
    extensions: {
      getPanelSize: {
        resolve() {
          return 0;
        },
      },
    },
  }),
};
